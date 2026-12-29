#!/usr/bin/env python3
"""Lists the licence of every dependency in THIRD_PARTY.md and stops on one that is not allowed.

Usage: scripts/licenses.py [--check]
"""
import json
import subprocess
import sys
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OK = {"MIT", "MIT-0", "Apache-2.0", "Apache-2.0 WITH LLVM-exception", "BSD-1-Clause", "BSD-2-Clause", "BSD-3-Clause", "ISC", "Zlib", "Unlicense", "CC0-1.0", "0BSD", "BSL-1.0", "Unicode-3.0", "Unicode-DFS-2016", "CDLA-Permissive-2.0", "MPL-2.0", "NCSA"}


def allowed(expr):
    """True when some choice in an SPDX expression uses only allowed licences."""
    expr = expr.replace("/", " OR ").replace("(", " ( ").replace(")", " ) ").replace(" WITH ", "_WITH_")
    text = " ".join(w if w in "()" else {"OR": "or", "AND": "and"}.get(w, str(w.replace("_WITH_", " WITH ") in OK)) for w in expr.split())
    return eval(text, {"__builtins__": {}})  # Only True, False, and, or and brackets are left.


meta = json.loads(subprocess.run(["cargo", "metadata", "--format-version", "1", "--locked"], cwd=ROOT, capture_output=True, text=True, check=True).stdout)
own, by, bad = set(meta["workspace_members"]), defaultdict(list), []
for p in meta["packages"]:
    if p["id"] in own:
        continue
    lic = (p["license"] or "").strip()
    by[lic or "none given"].append(f"{p['name']} {p['version']}")
    if not lic or not allowed(lic):
        bad.append(f"{p['name']} {p['version']}: {lic or 'none given'}")
out = "# Rust dependencies by licence\n\n" + "\n".join(f"## {k.replace('/', ' OR ')}\n\n{', '.join(sorted(v))}\n" for k, v in sorted(by.items(), key=lambda x: (-len(x[1]), x[0])))
f = ROOT / "THIRD_PARTY.md"
if bad:
    sys.exit("licence not allowed:\n" + "\n".join(bad))
if "--check" in sys.argv:
    if not f.exists() or f.read_text() != out:
        sys.exit("THIRD_PARTY.md is out of date; run scripts/licenses.py")
else:
    f.write_text(out)
print(sum(map(len, by.values())), "dependencies, all allowed")
