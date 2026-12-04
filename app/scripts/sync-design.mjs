// `pnpm sync:design`: copies the design tokens of the Siderea suite into this repository (SIDSHOW-22).
//
// The tokens are generated in the repository SidereaDesign (tokens/carbon.json -> dist/carbon.css). That repository is private and
// this one becomes public, so the build cannot reach it: docs/design/tokens.css is a checked-in copy, written only by this script.
// The header of the copy names the commit of SidereaDesign it was taken from.
//
//   pnpm sync:design [path-of-SidereaDesign]     default: SidereaDesign next to this repository

import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const repoDir = fileURLToPath(new URL("../..", import.meta.url));
const designDir = resolve(process.argv[2] ?? join(repoDir, "..", "SidereaDesign"));
const source = join(designDir, "dist", "carbon.css");
const target = join(repoDir, "docs", "design", "tokens.css");

if (!existsSync(source)) {
  console.error(`No dist/carbon.css in ${designDir}. Pass the path of the SidereaDesign checkout.`);
  process.exit(1);
}

const git = (...args) => execFileSync("git", ["-C", designDir, ...args], { encoding: "utf8" }).trim();

// A copy of uncommitted tokens would name a commit that does not contain them.
if (git("status", "--porcelain", "--", "tokens", "dist") !== "") {
  console.error("SidereaDesign has uncommitted changes in tokens/ or dist/. Commit them there first.");
  process.exit(1);
}

const commit = git("rev-parse", "--short", "HEAD");
const header = `/* Siderea Show: copy of dist/carbon.css from SidereaDesign at commit ${commit}.
   Do not edit. The values live in tokens/carbon.json of SidereaDesign; \`pnpm sync:design\` (in app/) writes this file. */
`;
writeFileSync(target, header + readFileSync(source, "utf8"));
console.log(`docs/design/tokens.css is SidereaDesign ${commit}.`);
