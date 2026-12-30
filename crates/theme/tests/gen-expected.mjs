// Writes `palette-expected.tsv` from the REAL `palette.ts`. It only reads that file.
//
//   node --experimental-strip-types gen-expected.mjs <path to palette.ts>
//
// Line: appearance, surface, ink, accent, contrast, added, removed, token, value.
// The `contrast-input` lines are: appearance, slider, result.
import { writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";

const source = process.argv[2];
if (!source) throw new Error("pass the path to palette.ts");
const { AURORA_INPUTS, CODEX_INPUTS, contrastInput, derivePalette } = await import(
  pathToFileURL(resolve(source)).href
);

const lines = [];
const sliders = [0, 10, 25, 40, 50, 60, 75, 90, 100];
// Inputs that reach the branches the shipped ones do not: white-on-accent,
// black-on-accent, a non-stock surface and ink, and the stock accent hover.
const extra = {
  dark: [
    { ...AURORA_INPUTS.dark, surface: "#111111" },
    { ...AURORA_INPUTS.dark, surface: "#101820", ink: "#e8e6e3", accent: "#e0b341" },
    { ...AURORA_INPUTS.dark, accent: "#0a84ff" },
    { ...AURORA_INPUTS.dark, accent: "#2b4acb" },
  ],
  light: [
    { ...AURORA_INPUTS.light, surface: "#111111" },
    { ...AURORA_INPUTS.light, surface: "#fdf6e3", ink: "#073642", accent: "#268bd2" },
    { ...AURORA_INPUTS.light, accent: "#8a3ffc" },
  ],
};

for (const appearance of ["dark", "light"]) {
  for (const slider of sliders) {
    lines.push(["contrast-input", appearance, slider, contrastInput(appearance, slider)]);
  }
  for (const base of [AURORA_INPUTS[appearance], CODEX_INPUTS[appearance], ...extra[appearance]]) {
    for (const slider of sliders) {
      const inputs = { ...base, contrast: contrastInput(appearance, slider) };
      for (const [token, value] of Object.entries(derivePalette(inputs, appearance))) {
        lines.push([
          appearance,
          inputs.surface,
          inputs.ink,
          inputs.accent,
          inputs.contrast,
          inputs.diffAdded,
          inputs.diffRemoved,
          token,
          value,
        ]);
      }
    }
  }
}

writeFileSync(
  new URL("./palette-expected.tsv", import.meta.url),
  `${lines.map((l) => l.join("\t")).join("\n")}\n`,
);
console.log(`${lines.length} lines`);
