import { execSync } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const version = process.argv[2];
if (!/^\d+\.\d+\.\d+$/.test(version ?? "")) {
	console.error("Usage: bun run release <major.minor.patch>");
	process.exit(1);
}

const root = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const run = (command) => execSync(command, { cwd: root, stdio: "inherit" });
const tag = `v${version}`;
const versionFiles = [
	"Desktop/package.json",
	"Desktop/src-tauri/tauri.conf.json",
	"Desktop/src-tauri/Cargo.toml",
	"Desktop/src-tauri/Cargo.lock",
	"installer-app/package.json",
	"installer-app/src-tauri/tauri.conf.json",
	"installer-app/src-tauri/Cargo.toml",
	"installer-app/src-tauri/Cargo.lock",
	"installer/gloom.iss"
];

const branch = execSync("git rev-parse --abbrev-ref HEAD", { cwd: root }).toString().trim();
if (branch !== "main") {
	console.error(`Releases must be cut from main (currently on ${branch}).`);
	process.exit(1);
}

const worktree = execSync("git status --porcelain", { cwd: root }).toString().trim();
if (worktree) {
	console.error("Commit the verified source changes before cutting a release.");
	process.exit(1);
}

if (execSync(`git tag --list ${tag}`, { cwd: root }).toString().trim()) {
	console.error(`Tag ${tag} already exists.`);
	process.exit(1);
}

run(`python scripts/stamp_version.py ${version}`);

const changed = execSync(`git diff --name-only -- ${versionFiles.join(" ")}`, { cwd: root })
	.toString()
	.split(/\r?\n/)
	.filter(Boolean);
const missing = versionFiles.filter((file) => !changed.includes(file));
if (missing.length > 0) {
	console.error(`Version bump did not modify: ${missing.join(", ")}`);
	process.exit(1);
}

run(`git commit -m "chore(release): ${tag}" -- ${versionFiles.join(" ")}`);
run(`git tag ${tag}`);
run("git push");
run(`git push origin ${tag}`);

console.log(`${tag} pushed. The release workflow will build and publish it.`);
