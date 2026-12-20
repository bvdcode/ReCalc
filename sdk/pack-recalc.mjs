import { execFileSync } from "node:child_process";
import { cp, mkdir, mkdtemp, rename, rm, writeFile } from "node:fs/promises";
import { join } from "node:path";

export const packageName = "@bvdcode/recalc";

export async function packRecalc(root, dist, sheet, version) {
  const output = join(root, "dist-tarballs");
  await mkdir(output, { recursive: true });
  const stage = await mkdtemp(join(output, "recalc-"));
  try {
    const manifest = {
      name: packageName,
      version,
      private: true,
      description: "ReCalc spreadsheet editor and WebAssembly engine",
      repository: "github:bvdcode/ReCalc",
      license: sheet.license,
      type: sheet.type,
      types: sheet.types,
      main: sheet.main,
      sideEffects: sheet.sideEffects,
      bin: sheet.bin,
      exports: {
        ...sheet.exports,
        "./engine": {
          types: "./dist/pkg/casual_calc_wasm.d.ts",
          default: "./dist/pkg/casual_calc_wasm.js",
        },
        "./engine.wasm": "./dist/pkg/casual_calc_wasm_bg.wasm",
        "./package.json": "./package.json",
      },
    };
    await writeFile(join(stage, "package.json"), JSON.stringify(manifest, null, 2) + "\n");
    await cp(join(root, "LICENSE"), join(stage, "LICENSE"));
    await cp(join(root, "sdk/packages/sheet/bin"), join(stage, "bin"), { recursive: true });
    await cp(dist, join(stage, "dist"), { recursive: true });
    await cp(join(root, "LICENSE"), join(stage, "dist/LICENSE.txt"));
    // Font slices are resolved from a manifest at runtime, outside the static import graph.
    await cp(join(root, "webapp/fonts/cjk"), join(stage, "dist/fonts/cjk"), { recursive: true });
    const filename = execFileSync("npm", ["pack", "--ignore-scripts", "--silent"], {
      cwd: stage,
      encoding: "utf8",
    }).trim();
    const archive = join(output, `recalc-${version}.tgz`);
    await rename(join(stage, filename), archive);
    process.stdout.write(`Packed ${archive}\n`);
  } finally {
    await rm(stage, { recursive: true });
  }
}
