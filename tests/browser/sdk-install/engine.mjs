import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { basename } from "node:path";
import * as engine from "@bvdcode/recalc/engine";

const read = (specifier) => readFileSync(new URL(import.meta.resolve(specifier)));
const { name, version, private: isPrivate } = JSON.parse(read("@bvdcode/recalc/package.json"));
assert.equal(basename(process.env.RECALC_TARBALL), `recalc-${version}.tgz`);
assert.equal(isPrivate, true);
assert.deepEqual(JSON.parse(read("@bvdcode/recalc/dist/opencalc-assets.json")), { name, version });
assert.ok(read("@bvdcode/recalc/dist/fonts/cjk/manifest.json").length);
assert.ok(read("@bvdcode/recalc/dist/fonts/cjk/jp-sans-400/000.woff2").length);

engine.initSync({ module: read("@bvdcode/recalc/engine.wasm") });
engine.session_new();
engine.session_set_cell(0, 0, 0, "21");
engine.session_set_cell(0, 1, 0, "=A1*2");
assert.equal(engine.session_evaluate(0, "A2"), "42");
engine.session_open(engine.session_save());
assert.equal(engine.session_evaluate(0, "A2"), "42");
