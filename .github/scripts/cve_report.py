"""Turn the daily CVE scan's JSON reports into the tracking issue's details.

Writes two GitHub Actions step outputs: `details` (markdown) and `fingerprint`
(changes only when the set of findings changes).

Stdlib only. Advisory titles are deliberately left out: they are third-party
text, and an `@name` in one would notify that user from our issue.
"""

import hashlib
import json
import os
import sys
from pathlib import Path

MAX_ROWS = 100  # keeps the body well under GitHub's 65536-character limit


def load(path):
    try:
        return json.loads(Path(path).read_text())
    except (OSError, ValueError):
        return None


def trivy_findings(report):
    """(package, id, severity, installed, fixed) rows, secrets included."""
    rows = set()
    for result in report.get("Results") or []:
        for v in result.get("Vulnerabilities") or []:
            rows.add(
                (
                    v.get("PkgName", "?"),
                    v.get("VulnerabilityID", "?"),
                    v.get("Severity", "?"),
                    v.get("InstalledVersion", "?"),
                    v.get("FixedVersion") or "none",
                )
            )
        for s in result.get("Secrets") or []:
            rows.add(
                (
                    result.get("Target", "?"),
                    s.get("RuleID", "?"),
                    s.get("Severity", "?"),
                    "secret",
                    "remove it",
                )
            )
    return sorted(rows)


def pip_findings(report):
    rows = set()
    for dep in report.get("dependencies") or []:
        for v in dep.get("vulns") or []:
            rows.add(
                (
                    dep.get("name", "?"),
                    v.get("id", "?"),
                    "-",
                    dep.get("version", "?"),
                    ", ".join(v.get("fix_versions") or []) or "none",
                )
            )
    return sorted(rows)


def table(rows):
    def cell(value):
        return "`" + str(value).replace("|", "/").replace("`", "'") + "`"

    lines = [
        "| Package | ID | Severity | Installed | Fixed in |",
        "| --- | --- | --- | --- | --- |",
    ]
    lines += ["| " + " | ".join(map(cell, row)) + " |" for row in rows[:MAX_ROWS]]
    if len(rows) > MAX_ROWS:
        lines.append(f"\n{len(rows) - MAX_ROWS} more not shown; see the run log.")
    return "\n".join(lines)


def build(outcomes, reports):
    """outcomes and reports are keyed by 'pip-audit' and 'trivy'."""
    sections, keys = [], []
    if outcomes.get("build") == "failure":
        sections.append("### App image build failed\n\nThe image was not scanned.")
        keys.append("build")

    for name, heading, parse in (
        ("trivy", "App image (Trivy)", trivy_findings),
        ("pip-audit", "Python dependencies (pip-audit)", pip_findings),
    ):
        if outcomes.get(name) != "failure":
            continue
        report = reports.get(name)
        rows = parse(report) if report else []
        if rows:
            sections.append(f"### {heading}: {len(rows)}\n\n{table(rows)}")
            keys += [f"{name}:{row[0]}:{row[1]}" for row in rows]
        else:
            # A failed step with nothing to list is a scanner error, not "clean".
            sections.append(
                f"### {heading}: no findings could be read\n\n"
                "The step failed without a usable report; check the run log."
            )
            keys.append(f"{name}:unreadable")

    fingerprint = hashlib.sha256("\n".join(sorted(keys)).encode()).hexdigest()[:16]
    return "\n\n".join(sections), fingerprint


def main():
    details, fingerprint = build(
        {
            "build": os.environ.get("BUILD"),
            "trivy": os.environ.get("TRIVY_APP"),
            "pip-audit": os.environ.get("PIP_AUDIT"),
        },
        {"trivy": load(sys.argv[1]), "pip-audit": load(sys.argv[2])},
    )
    with open(os.environ["GITHUB_OUTPUT"], "a") as out:
        out.write(f"fingerprint={fingerprint}\n")
        out.write(f"details<<CVE_DETAILS_END\n{details}\nCVE_DETAILS_END\n")
    print(details or "No gating findings.")


if __name__ == "__main__":
    main()
