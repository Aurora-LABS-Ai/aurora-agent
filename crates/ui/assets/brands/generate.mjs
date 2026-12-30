// Writes the brand marks beside this file, from the same artwork today's window
// draws (`src/apps/agent/settings/provider-marks.ts`):
//   - @lobehub/icons (MIT, Copyright (c) 2023 LobeHub; see LICENSE-lobehub.txt)
//   - Command Code's mark, from provider-marks.ts
//   - kenari, Modal and Verda's own published marks, from public/brand/
//
// node generate.mjs <main checkout>     (needs its node_modules)

import { copyFileSync, mkdtempSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const repo = process.argv[2];
if (!repo) throw new Error("usage: node generate.mjs <main checkout>");
const out = dirname(fileURLToPath(import.meta.url));
const modules = join(repo, "node_modules");
const pnpm = join(modules, ".pnpm");
const esbuildDir = readdirSync(pnpm).find((name) => name.startsWith("esbuild@"));
const esbuild = createRequire(import.meta.url)(join(pnpm, esbuildDir, "node_modules", "esbuild"));

// brand key -> [component, variant], as PROVIDER_MARKS has them.
const marks = {
  anthropic: ["Claude", "Color"], openai: ["OpenAI", "Mono"], antigravity: ["Antigravity", "Color"],
  codex: ["Codex", "Color"], cursor: ["Cursor", "Mono"], opencode: ["OpenCode", "Mono"],
  deepseek: ["DeepSeek", "Color"], zai: ["ZAI", "Mono"], zhipu: ["Zhipu", "Color"],
  minimax: ["Minimax", "Color"], fireworks: ["Fireworks", "Color"], lmstudio: ["LmStudio", "Mono"],
  ollama: ["Ollama", "Mono"], openrouter: ["OpenRouter", "Color"], groq: ["Groq", "Mono"],
  together: ["Together", "Color"], mistral: ["Mistral", "Color"], cohere: ["Cohere", "Color"],
  perplexity: ["Perplexity", "Color"], xai: ["XAI", "Mono"], google: ["Google", "Color"],
  qwen: ["Qwen", "Color"], moonshot: ["Kimi", "Mono"], siliconcloud: ["SiliconCloud", "Color"],
  novita: ["Novita", "Color"], deepinfra: ["DeepInfra", "Color"], hyperbolic: ["Hyperbolic", "Color"],
  cerebras: ["Cerebras", "Color"], sambanova: ["SambaNova", "Color"], nvidia: ["Nvidia", "Color"],
  azure: ["AzureAI", "Mono"], bedrock: ["Bedrock", "Color"], vertex: ["VertexAI", "Mono"],
  huggingface: ["HuggingFace", "Color"], replicate: ["Replicate", "Mono"], meta: ["Meta", "Color"],
  doubao: ["Doubao", "Color"], stepfun: ["Stepfun", "Mono"], nebius: ["Nebius", "Mono"],
  vllm: ["Vllm", "Mono"], xinference: ["Xinference", "Mono"],
};

const entry = [
  `import React from "react";`,
  `import { renderToStaticMarkup } from "react-dom/server";`,
  ...Object.entries(marks).map(
    ([key, [name, variant]]) => `import ${key} from "@lobehub/icons/es/${name}/components/${variant}";`,
  ),
  `export default Object.fromEntries(Object.entries({ ${Object.keys(marks).join(", ")} })`,
  `  .map(([key, Mark]) => [key, renderToStaticMarkup(React.createElement(Mark, { size: 64 }))]));`,
].join("\n");

const bundle = join(mkdtempSync(join(tmpdir(), "brands-")), "marks.cjs");
await esbuild.build({
  stdin: { contents: entry, resolveDir: repo, loader: "js" },
  bundle: true,
  platform: "node",
  format: "cjs",
  outfile: bundle,
  logLevel: "warning",
});
const rendered = createRequire(import.meta.url)(bundle).default;

// The title is for a browser's tooltip; the style attribute is page layout.
const clean = (svg) => svg.replace(/<title>[^<]*<\/title>/g, "").replace(/ style="flex:none;line-height:1"/g, "");
for (const [key, svg] of Object.entries(rendered)) writeFileSync(join(out, `${key}.svg`), clean(svg) + "\n");

const source = readFileSync(join(repo, "src/apps/agent/settings/provider-marks.ts"), "utf8");
const commandCode = source.slice(source.indexOf("const CommandCodeMono"), source.indexOf("export const PROVIDER_MARKS"));
const paths = [...commandCode.matchAll(/d: "([^"]+)"/g)].map((match) => match[1]);
if (paths.length !== 2) throw new Error(`Command Code's mark: expected 2 paths, found ${paths.length}`);
writeFileSync(
  join(out, "commandcode.svg"),
  `<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 446 446" fill="currentColor">` +
    `<path fill-rule="evenodd" clip-rule="evenodd" d="${paths[0]}"/><path d="${paths[1]}"/></svg>\n`,
);

for (const file of ["kenari.png", "modal.svg", "verda.svg"]) {
  copyFileSync(join(repo, "public", "brand", file), join(out, file));
}
copyFileSync(join(modules, "@lobehub", "icons", "LICENSE"), join(out, "LICENSE-lobehub.txt"));
console.log(`${Object.keys(rendered).length + 4} marks written to ${out}`);
