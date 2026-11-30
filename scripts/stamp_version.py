#!/usr/bin/env python3
"""Stamp one release version across every build manifest before CI builds.

Usage: python scripts/stamp_version.py <version> [versionCode]
"""

from __future__ import annotations

import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def stamp_cargo(version: str) -> None:
    for rel_path in ["Desktop/src-tauri/Cargo.toml", "installer-app/src-tauri/Cargo.toml"]:
        path = ROOT / rel_path
        if not path.exists():
            continue
        lines = path.read_text(encoding="utf-8").splitlines(keepends=True)
        in_package = False
        for index, line in enumerate(lines):
            stripped = line.strip()
            if stripped.startswith("["):
                in_package = stripped == "[package]"
                continue
            if in_package and stripped.startswith("version") and "=" in stripped:
                lines[index] = re.sub(r'(^\s*version\s*=\s*")[^"]*(")', rf"\g<1>{version}\g<2>", line)
                path.write_text("".join(lines), encoding="utf-8")
                break


def stamp_cargo_lock(relative: str, package_name: str, version: str) -> None:
    path = ROOT / relative
    if not path.exists():
        return
    text = path.read_text(encoding="utf-8")
    pattern = re.compile(
        rf'(?m)(\[\[package\]\]\r?\nname = "{re.escape(package_name)}"\r?\nversion = ")[^"]*(")'
    )
    text, count = pattern.subn(rf"\g<1>{version}\g<2>", text, count=1)
    if count != 1:
        raise SystemExit(f"Could not update {package_name} in {relative}")
    path.write_text(text, encoding="utf-8")


def stamp_json(relative: str, version: str) -> None:
    path = ROOT / relative
    if not path.exists():
        return
    data = json.loads(path.read_text(encoding="utf-8"))
    data["version"] = version
    path.write_text(json.dumps(data, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


def compute_version_code(version: str, explicit_code: str | None = None) -> int:
    path = ROOT / "Android/app/build.gradle.kts"
    current_code = 0
    if path.exists():
        match = re.search(r"(?m)^\s*versionCode\s*=\s*(\d+)", path.read_text(encoding="utf-8"))
        if match:
            current_code = int(match.group(1))

    parts = [int(p) for p in version.split(".")]
    # Standard GLOOM semantic versionCode: major * 100 + minor * 10 + patch (e.g. 1.9.5 -> 195)
    semver_code = parts[0] * 100 + parts[1] * 10 + parts[2]

    candidates = [current_code, semver_code]
    if explicit_code and explicit_code.isdigit():
        val = int(explicit_code)
        # Avoid low runner build counters overriding higher semver codes
        if val >= semver_code:
            candidates.append(val)

    return max(candidates)


def stamp_android(version: str, version_code: int) -> None:
    path = ROOT / "Android/app/build.gradle.kts"
    if not path.exists():
        return
    text = path.read_text(encoding="utf-8")
    text, code_count = re.subn(r"(?m)^(\s*versionCode\s*=\s*)\d+", rf"\g<1>{version_code}", text, count=1)
    text, name_count = re.subn(r'(?m)^(\s*versionName\s*=\s*)"[^"]*"', rf'\g<1>"{version}"', text, count=1)
    if code_count != 1 or name_count != 1:
        raise SystemExit("Could not update versionCode/versionName in build.gradle.kts")
    path.write_text(text, encoding="utf-8")


def stamp_iss(version: str) -> None:
    for name in ["installer/gloom.iss"]:
        path = ROOT / name
        if path.exists():
            text = path.read_text(encoding="utf-8")
            text = re.sub(r'(?m)^#define\s+MyAppVersion\s+"[^"]*"', f'#define MyAppVersion "{version}"', text)
            path.write_text(text, encoding="utf-8")


def main() -> int:
    if len(sys.argv) < 2:
        print("usage: stamp_version.py <version> [versionCode]", file=sys.stderr)
        return 2

    version = sys.argv[1].strip().removeprefix("v")
    if not re.fullmatch(r"\d+\.\d+\.\d+", version):
        print(f"Invalid semantic version: {version}", file=sys.stderr)
        return 2

    explicit_code = sys.argv[2] if len(sys.argv) > 2 else None
    version_code = compute_version_code(version, explicit_code)

    stamp_cargo(version)
    stamp_cargo_lock("Desktop/src-tauri/Cargo.lock", "gloom", version)
    stamp_cargo_lock("installer-app/src-tauri/Cargo.lock", "gloom-installer", version)
    stamp_json("Desktop/src-tauri/tauri.conf.json", version)
    stamp_json("Desktop/package.json", version)
    stamp_json("installer-app/src-tauri/tauri.conf.json", version)
    stamp_json("installer-app/package.json", version)
    stamp_android(version, version_code)
    stamp_iss(version)
    print(f"Stamped release version {version} (versionCode {version_code})")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
