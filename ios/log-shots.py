"""Puts the test's screenshots (small copies) and crash reasons into the log, for
those who cannot download the run's files. The vault in them is made up."""

import base64
import json
import pathlib
import subprocess
import sys

folder = pathlib.Path(sys.argv[1])
for test in json.loads((folder / "manifest.json").read_text()):
    for a in test["attachments"]:
        file, name = folder / a["exportedFileName"], a["suggestedHumanReadableName"]
        if file.suffix == ".png":
            subprocess.run(
                ["sips", "-s", "format", "jpeg", "-s", "formatOptions", "60", "--resampleWidth", "420", file, "--out", "/tmp/shot.jpg"],
                check=True, stdout=subprocess.DEVNULL)
            print("SHOT", name.replace(" ", "_"), base64.b64encode(pathlib.Path("/tmp/shot.jpg").read_bytes()).decode())

for file in [*folder.glob("*.ips"), *pathlib.Path(sys.argv[2]).glob("*.ips")]:
    crash = json.loads(file.read_text().split("\n", 1)[1])
    print("CRASH", crash.get("procName"), crash.get("exception"), crash.get("termination"), crash.get("asi"))
    images = crash["usedImages"]
    for f in crash["threads"][crash["faultingThread"]]["frames"][:25]:
        print("   ", f.get("symbol"), images[f["imageIndex"]].get("name"), f.get("sourceFile"), f.get("sourceLine"))
