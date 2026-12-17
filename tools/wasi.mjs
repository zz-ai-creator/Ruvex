// Run only the locally built interpreter. The working directory contains the images.
import { readFileSync } from "node:fs";
import { WASI } from "node:wasi";
const [binary, ...args] = process.argv.slice(2);
const wasi = new WASI({
    version: "preview1",
    args: ["ruvex", ...args],
    preopens: { ".": process.cwd() },
});
const module = await WebAssembly.compile(readFileSync(binary));
const instance = await WebAssembly.instantiate(module, wasi.getImportObject());
process.exitCode = wasi.start(instance);
