// Writes `split-expected.tsv` by running the REAL `splitTurn` over made-up
// turns, long and odd ones included. It only reads `split-turn.ts`.
//
//   node gen-split.mjs <repo with node_modules>
//
// Line: rows (`;`-separated), tab, parts (`[a b]!` a closed card, `[a]` an open
// one, a bare id a plain row), tab, card tallies.
// A row: kind:id:extra.
import { createRequire } from "node:module";
import { readFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";

const repo = process.argv[2];
if (!repo) throw new Error("pass the path of the Aurora repository");
const require = createRequire(resolve(repo, "package.json"));
const ts = require("typescript");

const source = readFileSync(
  resolve(repo, "src/apps/agent/components/conversation/work-log/split-turn.ts"),
  "utf8",
);
const compiled = ts.transpileModule(source, {
  compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
}).outputText;
// The placement is read from the argument text by another module; here the text
// is already the answer.
const stub = () => ({
  streamedPlacementOf: (args, settled) => (args === "?" ? (settled ? "dock" : null) : args),
});
const exports = {};
new Function("require", "exports", compiled)(stub, exports);
const { splitTurn } = exports;

let seed = 11;
const rand = () => {
  seed = (seed * 1103515245 + 12345) % 2147483648;
  return seed / 2147483648;
};
const pick = (list) => list[Math.floor(rand() * list.length)];

const TOOLS = ["grep", "file_read", "shell_execute", "shell_spawn", "ask_question", "TaskCreate", "plan_write"];

function row(i) {
  const id = `r${i}`;
  const roll = rand();
  if (roll < 0.24) return { kind: "content", id, extra: String(pick([1, 30, 299, 599, 600, 601, 6248])) };
  // Astral characters count two each, as JavaScript counts them.
  if (roll < 0.3) return { kind: "emoji", id, extra: String(pick([299, 300, 301])) };
  if (roll < 0.42) return { kind: "thinking", id, extra: "" };
  if (roll < 0.64) return { kind: "tools", id, extra: Array.from({ length: 1 + Math.floor(rand() * 3) }, () => pick(TOOLS.filter((t) => t !== "ask_question"))).join(",") };
  if (roll < 0.72) return { kind: "tools", id, extra: pick(["ask_question", "ask_question,grep", "grep,ask_question"]) };
  if (roll < 0.82) return { kind: "artifact", id, extra: pick(["inline", "dock", "?"]) };
  if (roll < 0.86) return { kind: "chapter", id, extra: "" };
  return { kind: pick(["agent_report", "process_beat", "notice", "compaction"]), id, extra: "" };
}

function timeline({ kind, id, extra }) {
  switch (kind) {
    case "content":
      return { type: "content", id, text: "r".repeat(Number(extra)) };
    case "emoji":
      return { type: "content", id, text: "🎉".repeat(Number(extra)) };
    case "thinking":
      return { type: "thinking", id, text: "hm" };
    case "tools":
      return { type: "tools", id, tools: extra.split(",").map((name, i) => ({ id: `${id}-${i}`, name, arguments: "{}" })) };
    case "artifact":
      return { type: "artifact", id, call: { id: `${id}-call`, name: "present_artifact", arguments: extra } };
    case "chapter":
      return { type: "chapter", id, title: "t" };
    default:
      return { type: kind, id, text: "x" };
  }
}

const lines = [];
for (let turn = 0; turn < 1500; turn += 1) {
  const length = turn % 100 === 99 ? 400 : 1 + Math.floor(rand() * (turn % 7 === 0 ? 4 : 30));
  const rows = Array.from({ length }, (_, i) => row(i));
  const { parts } = splitTurn(rows.map(timeline));
  const outline = parts
    .map((p) => (p.kind === "card" ? `[${p.work.map((w) => w.row.id).join(" ")}]${p.closed ? "!" : ""}` : p.item.row.id))
    .join(" ");
  const tallies = parts
    .filter((p) => p.kind === "card")
    .map((p) => `${p.tally.thoughts}/${p.tally.calls}/${p.tally.reads}/${p.tally.commands}/${p.tally.firstCallId ?? "-"}`)
    .join(" ");
  lines.push([rows.map((r) => `${r.kind}:${r.id}:${r.extra}`).join(";"), outline, tallies].join("\t"));
}
writeFileSync(new URL("./split-expected.tsv", import.meta.url), `${lines.join("\n")}\n`);
console.log(`${lines.length} turns`);
