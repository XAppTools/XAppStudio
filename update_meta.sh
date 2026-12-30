#!/usr/bin/env bash
set -euo pipefail

mkdir -p upload
gh api "repos/$GITHUB_REPOSITORY/releases" --paginate --slurp > upload/releases.json
python3 - <<'PY'
import json
import xml.etree.ElementTree as ET
from pathlib import Path

component = ET.Element("component", type="desktop-application")
ET.SubElement(component, "id").text = "xapp-gui"
ET.SubElement(component, "name").text = "XAppStudio"
ET.SubElement(component, "summary").text = "Build, inspect, sign and install iOS applications"
ET.SubElement(component, "launchable", type="desktop-id").text = "xapp-gui.desktop"
history = ET.SubElement(component, "releases")
for page in json.loads(Path("upload/releases.json").read_text()):
    for item in page:
        if item["draft"] or not item["published_at"]:
            continue
        release = ET.SubElement(history, "release", version=item["tag_name"].removeprefix("v"),
                                date=item["published_at"][:10])
        ET.SubElement(release, "url", type="details").text = item["html_url"]
        if item["body"]:
            ET.SubElement(ET.SubElement(release, "description"), "p").text = item["body"]
if not len(history):
    raise SystemExit("No published releases")
ET.indent(component)
ET.ElementTree(component).write("upload/xapp-gui.metainfo.xml", encoding="utf-8", xml_declaration=True)
PY
