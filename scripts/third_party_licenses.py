"""Print the licenses of every crate linked into naru-paint for a target."""

import json
import pathlib
import re
import subprocess
import sys

NAMES = re.compile(r"(licen[sc]e|copying|notice|copyright|unlicense)", re.I)


def cargo(*args):
    return subprocess.run(["cargo", *args, "--locked"], check=True, capture_output=True, encoding="utf-8").stdout


def main(target):
    tree = cargo("tree", "-p", "naru-paint", "--target", target, "--edges", "normal", "--prefix", "none", "--format", "{p}")
    linked = {tuple(line.split()[:2]) for line in tree.splitlines() if line}
    packages = json.loads(cargo("metadata", "--format-version", "1", "--filter-platform", target))["packages"]
    count = 0
    for package in sorted(packages, key=lambda p: (p["name"], p["version"])):
        if package["source"] is None or (package["name"], "v" + package["version"]) not in linked:
            continue
        count += 1
        print("=" * 78)
        print(package["name"], package["version"], "-", package["license"] or "see license file")
        print(package["repository"] or "")
        root = pathlib.Path(package["manifest_path"]).parent
        texts = [p for p in sorted(root.iterdir()) if p.is_file() and NAMES.search(p.name)]
        for path in texts:
            print("\n---", path.name, "---\n")
            print(path.read_text(encoding="utf-8", errors="replace").strip())
        if not texts:
            print("\nNo license file is included in the package.")
            print("no license file:", package["name"], package["version"], package["license"], file=sys.stderr)
    if count == 0:
        sys.exit("no third-party crates found")
    print(count, "crates", file=sys.stderr)


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    main(sys.argv[1])
