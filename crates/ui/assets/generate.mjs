// Writes `icons/*.svg` and `../src/names.rs` from today's `AgentIcon.tsx`, so the
// two windows draw the same marks. It only reads that file.
//
//   node generate.mjs <repo with node_modules>
import { createRequire } from "node:module";
import { mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { resolve } from "node:path";

const repo = process.argv[2];
if (!repo) throw new Error("pass the path of the Aurora repository");
const require = createRequire(resolve(repo, "package.json"));
const ts = require("typescript");
const React = require("react");
const { renderToStaticMarkup } = require("react-dom/server");

const source = readFileSync(resolve(repo, "src/apps/agent/shared/AgentIcon.tsx"), "utf8");
const compiled = ts.transpileModule(source, {
  compilerOptions: { module: ts.ModuleKind.CommonJS, jsx: ts.JsxEmit.React, target: ts.ScriptTarget.ES2022, esModuleInterop: true },
}).outputText;
const exports = {};
new Function("require", "exports", compiled)(require, exports);
const AgentIcon = exports.AgentIcon;

const union = source.match(/export type AgentIconName =([\s\S]*?);\r?\n/)[1];
const names = [...union.replace(/\/\/.*$/gm, "").matchAll(/"([a-z0-9-]+)"/g)].map((m) => m[1]);

const render = (name, extra = {}) =>
  renderToStaticMarkup(React.createElement(AgentIcon, { name, size: 24, ...extra }));

const frame = (body, strokeWidth) =>
  `<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="${strokeWidth}" stroke-linecap="round" stroke-linejoin="round">${body}</svg>\n`;

const inner = (markup) => markup.replace(/^<svg[^>]*>/, "").replace(/<\/svg>$/, "");

const clean = (body) => body.replace(/ data-(part|solid)="[^"]*"/g, "").replace(/currentColor/g, "#000");

// A filled twin paints its detail in the colour behind it. An icon here is one
// colour, so the detail becomes a hole: white shows, black is cut out.
const solid = (body) =>
  `<mask id="cut" maskUnits="userSpaceOnUse" x="0" y="0" width="24" height="24"><g stroke="#fff">${body
    .replace(/ data-(part|solid)="[^"]*"/g, "")
    .replace(/var\([^()]*(\([^()]*\))?[^()]*\)/g, "#000")
    .replace(/currentColor/g, "#fff")}</g></mask><rect width="24" height="24" fill="#000" stroke="none" mask="url(#cut)"/>`;

const here = fileURLToPath(new URL(".", import.meta.url));
rmSync(`${here}icons`, { recursive: true, force: true });
mkdirSync(`${here}icons`, { recursive: true });

const all = [];
const write = (file, svg) => {
  writeFileSync(`${here}icons/${file}.svg`, svg);
  all.push(file);
};
for (const name of names) {
  const outline = render(name);
  write(name, frame(outline.includes("var(") ? solid(inner(outline)) : clean(inner(outline)), 2));
  const filled = render(name, { solid: true });
  if (filled.includes("data-solid")) write(`${name}-solid`, frame(solid(inner(filled)), 2));
}
// The marks a tool row settles to are drawn heavier (`ToolCallCard.tsx`).
for (const name of ["check", "close"]) write(`${name}-bold`, frame(clean(inner(render(name))), 2.6));
// The "jump to latest" arrow, drawn on its own 20-unit grid (`JumpToLatest.tsx`).
write(
  "jump-arrow",
  `<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20" viewBox="0 0 20 20" fill="none"><path d="M10 4.2v5.2" stroke="#000" stroke-width="1.9" stroke-linecap="round"/><path d="M6.4 10.6h7.2L10 15.6z" fill="#000" stroke="#000" stroke-width="1.6" stroke-linejoin="round"/></svg>\n`,
);

// Not in `AgentIcon.tsx`: the code editor's undo and redo buttons.
write("undo", frame(`<path d="M9 14 4 9l5-5"></path><path d="M4 9h10.5a5.5 5.5 0 0 1 0 11H11"></path>`, 2));
write("redo", frame(`<path d="m15 14 5-5-5-5"></path><path d="M20 9H9.5a5.5 5.5 0 0 0 0 11H13"></path>`, 2));
// Nor these: every row of a menu has an icon in this window.
write("cut", frame(`<circle cx="6.5" cy="17.5" r="3"></circle><circle cx="17.5" cy="17.5" r="3"></circle><path d="M8.3 15.1 17 3.5"></path><path d="M15.7 15.1 7 3.5"></path>`, 2));
write("paste", frame(`<rect x="4.5" y="4.5" width="15" height="16" rx="2.5"></rect><path d="M9 4.5V4a1 1 0 0 1 1-1h4a1 1 0 0 1 1 1v.5a2 2 0 0 1-2 2h-2a2 2 0 0 1-2-2z"></path>`, 2));
write("select-all", frame(`<path d="M4 8V6a2 2 0 0 1 2-2h2M11 4h2M16 4h2a2 2 0 0 1 2 2v2M20 11v2M20 16v2a2 2 0 0 1-2 2h-2M13 20h-2M8 20H6a2 2 0 0 1-2-2v-2M4 13v-2"></path><path d="M9 12h6"></path>`, 2));
write("info", frame(`<circle cx="12" cy="12" r="8.5"></circle><path d="M12 11.5v4.5"></path><path d="M12 8v.01"></path>`, 2));
write("unread", frame(`<path d="M12.5 4H6.5A2.5 2.5 0 0 0 4 6.5v8A2.5 2.5 0 0 0 6.5 17H8v3.5l4-3.5h5.5a2.5 2.5 0 0 0 2.5-2.5V11"></path><circle cx="18.5" cy="5.5" r="2.5" fill="#000" stroke="none"></circle>`, 2));
write("duplicate", frame(`<rect x="8.5" y="8.5" width="12" height="12" rx="2.5"></rect><path d="M15.5 5.5A2 2 0 0 0 13.5 3.5h-8a2 2 0 0 0-2 2v8a2 2 0 0 0 2 2"></path><path d="M14.5 11.8v5.4M11.8 14.5h5.4"></path>`, 2));
write("save", frame(`<path d="M12 3.5v11"></path><path d="m7.5 10.5 4.5 4.5 4.5-4.5"></path><path d="M4.5 16.5v2a2 2 0 0 0 2 2h11a2 2 0 0 0 2-2v-2"></path>`, 2));
// The small window that stays on top (`mini`): into it, out of it, answer in it.
write("mini", frame(`<path d="M20.5 10V6.5A2.5 2.5 0 0 0 18 4H6a2.5 2.5 0 0 0-2.5 2.5V16A2.5 2.5 0 0 0 6 18.5h3.5"></path><rect x="13" y="14" width="8" height="6" rx="1.5"></rect>`, 2));
write("expand", frame(`<path d="M14 4h6v6"></path><path d="m20 4-7 7"></path><path d="M10 20H4v-6"></path><path d="m4 20 7-7"></path>`, 2));
write("reply", frame(`<path d="M9 7 4.5 11.5 9 16"></path><path d="M5 11.5h9a5 5 0 0 1 5 5V18"></path>`, 2));

const pascal = (name) => name.replace(/(^|-)([a-z0-9])/g, (_, __, c) => c.toUpperCase());
writeFileSync(
  `${here}../src/names.rs`,
  `// Generated by \`assets/generate.mjs\` from \`AgentIcon.tsx\`. Do not edit.

/// Aurora's icon set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Name {
${all.map((n) => `    ${pascal(n)},`).join("\n")}
}

impl Name {
    pub const ALL: [Name; ${all.length}] = [
${all.map((n) => `        Name::${pascal(n)},`).join("\n")}
    ];

    /// Where the icon is in [\`crate::Assets\`].
    pub const fn path(self) -> &'static str {
        match self {
${all.map((n) => `            Name::${pascal(n)} => "aurora/${n}.svg",`).join("\n")}
        }
    }
}
`,
);
console.log(`${all.length} icons`);
