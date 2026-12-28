/**
 * Puts the bundled luau-lsp beside a local server build, where the server looks first.
 *
 * Usage: node scripts/fetch-luau-lsp.mjs [folder]   (default: the newest local build's)
 */
import { dirname, resolve } from "node:path";
import { installLuauLsp, version } from "./lib/luau-lsp.mjs";
import { nativeBinary } from "./lib/native.mjs";

const dir = process.argv[2] ? resolve(process.argv[2]) : dirname(nativeBinary());
await installLuauLsp(process.platform, dir);
process.stdout.write(`luau-lsp ${version} is in ${dir}\n`);
