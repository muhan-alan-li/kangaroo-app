#!/usr/bin/env python3
"""Bundle the Rust engine's current city and role catalogs in the Swift UI."""
import json
from pathlib import Path
import re
import shutil

root = Path(__file__).resolve().parent.parent
core = root / "server" / "crates" / "kangaroo-core" / "src"
resources = root / "client" / "Sources" / "Kangaroo" / "Resources"
resources.mkdir(parents=True, exist_ok=True)
for filename in ("na_cities.tsv", "na_admin1.tsv"):
    shutil.copyfile(core / "data" / filename, resources / filename)

roles = (core / "roles.rs").read_text(encoding="utf-8")
catalog = {}
for rust_type, output_key, fields in (
    ("RoleKind", "kinds", ("key", "label", "blurb")),
    ("RoleFamily", "families", ("key", "label", "kind")),
):
    blocks = re.findall(rf"^    {rust_type} \{{\n(.*?)\n    \}},", roles, re.M | re.S)
    rows = []
    for block in blocks:
        row = {}
        for field in fields:
            match = re.search(rf'^        {field}: ("(?:[^"\\]|\\.)*"),$', block, re.M)
            if not match:
                raise ValueError(f"Missing {field} in {rust_type}")
            row[field] = json.loads(match.group(1))
        rows.append(row)
    if not rows:
        raise ValueError(f"No {rust_type} rows found")
    catalog[output_key] = rows
(resources / "roles.json").write_text(
    json.dumps(catalog, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
)
