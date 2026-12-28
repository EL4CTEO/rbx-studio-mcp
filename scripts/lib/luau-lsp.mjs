/**
 * The luau-lsp that ships inside the platform packages: one pinned release,
 * checked against its hash, with the Roblox types of the same version.
 *
 * To update: change `version`, then every hash (GitHub lists the archives'
 * digests on the release page) and run `npm run fetch:luau-lsp`.
 */
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { chmodSync, copyFileSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

export const version = "1.71.0";

const repo = "JohnnyMorganz/luau-lsp";
// Windows on ARM runs the x64 build; the macOS archive is universal.
const archives = {
  win32: ["luau-lsp-win64.zip", "161e790671463b39b2f5060df1846c2e7cb1caa62bb579d0e49c695045cf1693"],
  darwin: ["luau-lsp-macos.zip", "612629aebc90b80d5925409d42958bacbca4921879ed01474308af1324dea726"],
};
const types = "84bbaf1220752dd5ebc0c2e2141babc4be5913080f518f4d65d601419eefed72";

async function download(url, sha256) {
  const response = await fetch(url);
  if (!response.ok) throw new Error(`${url} answered ${response.status}`);
  const bytes = Buffer.from(await response.arrayBuffer());
  const actual = createHash("sha256").update(bytes).digest("hex");
  if (sha256 && actual !== sha256) throw new Error(`${url} has sha256 ${actual}, expected ${sha256}`);
  return bytes;
}

/** Puts luau-lsp, its types and its licence for `os` (win32 | darwin) in `dir`. */
export async function installLuauLsp(os, dir) {
  const [archive, sha256] = archives[os] ?? [];
  if (!archive) throw new Error(`no luau-lsp for ${os}`);
  const raw = `https://raw.githubusercontent.com/${repo}/${version}`;
  const [zip, definitions, licence] = await Promise.all([
    download(`https://github.com/${repo}/releases/download/${version}/${archive}`, sha256),
    download(`${raw}/scripts/globalTypes.PluginSecurity.d.luau`, types),
    download(`${raw}/LICENSE.md`),
  ]);
  const work = mkdtempSync(join(tmpdir(), "luau-lsp-"));
  try {
    writeFileSync(join(work, archive), zip);
    // The system tar on both platforms is bsdtar, which reads zip. Git Bash's is not.
    const tar = process.platform === "win32" ? join(process.env.SystemRoot ?? "C:\\Windows", "System32", "tar.exe") : "tar";
    execFileSync(tar, ["-xf", archive], { cwd: work });
    const exe = os === "win32" ? "luau-lsp.exe" : "luau-lsp";
    mkdirSync(dir, { recursive: true });
    copyFileSync(join(work, exe), join(dir, exe));
    if (os !== "win32") chmodSync(join(dir, exe), 0o755);
    writeFileSync(join(dir, "globalTypes.d.luau"), definitions);
    writeFileSync(join(dir, "luau-lsp.LICENSE.md"), licence);
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
}
