"""Signs an unsigned archive of the iPhone app and sends it to TestFlight.

    testflight.py Sandiq.xcarchive <build number>
    testflight.py Sandiq.xcarchive <build number> --dry-run TEAMID

The first form needs an App Store Connect team key with the Admin role in
ASC_KEY_ID, ASC_ISSUER_ID and ASC_KEY_P8. Apple keeps the distribution
certificate itself (cloud signing): there is no certificate to store here.
--dry-run stops before anything that needs the key. Standard library only: this
process holds the key.
"""

import base64
import json
import os
import pathlib
import plistlib
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.parse
import urllib.request

APP = "app.sandiq.ios"
EXTENSION = "app.sandiq.ios.autofill"
GROUP = "group.app.sandiq"
CAPABILITIES = {"APP_GROUPS": "App Groups", "AUTOFILL_CREDENTIAL_PROVIDER": "AutoFill Credential Provider"}


def b64(data: bytes) -> str:
    return base64.urlsafe_b64encode(data).rstrip(b"=").decode()


def raw_signature(der: bytes) -> bytes:
    """openssl writes an ECDSA signature as DER; a token wants r and s, 32 bytes each."""
    out, at = b"", 2
    for _ in range(2):
        size = der[at + 1]
        out += der[at + 2 : at + 2 + size].lstrip(b"\0").rjust(32, b"\0")
        at += 2 + size
    return out


def token(key_file: str) -> str:
    now = int(time.time())
    head = {"alg": "ES256", "kid": os.environ["ASC_KEY_ID"], "typ": "JWT"}
    claims = {"iss": os.environ["ASC_ISSUER_ID"], "iat": now, "exp": now + 600, "aud": "appstoreconnect-v1"}
    text = ".".join(b64(json.dumps(part).encode()) for part in (head, claims))
    der = subprocess.run(["openssl", "dgst", "-sha256", "-sign", key_file], input=text.encode(), capture_output=True, check=True).stdout
    return f"{text}.{b64(raw_signature(der))}"


def get(jwt: str, path: str, **query: str) -> list:
    url = f"https://api.appstoreconnect.apple.com/v1/{path}?{urllib.parse.urlencode(query)}"
    request = urllib.request.Request(url, headers={"Authorization": f"Bearer {jwt}"})
    try:
        with urllib.request.urlopen(request, timeout=60) as answer:
            return json.load(answer)["data"]
    except urllib.error.HTTPError as e:
        sys.exit(f"App Store Connect refused {path}: {e.code} {e.read().decode(errors='replace')[:600]}")


def check_account(jwt: str) -> str:
    """The team id, once everything made by hand is there (docs/iphone.md)."""
    missing, team = [], ""
    for name in (APP, EXTENSION):
        found = [b for b in get(jwt, "bundleIds", **{"filter[identifier]": name}) if b["attributes"]["identifier"] == name]
        if not found:
            missing.append(f"App ID {name}")
            continue
        team = found[0]["attributes"]["seedId"]
        on = {c["attributes"]["capabilityType"] for c in get(jwt, f"bundleIds/{found[0]['id']}/bundleIdCapabilities")}
        missing += [f"{title} in App ID {name}" for kind, title in CAPABILITIES.items() if kind not in on]
    if not get(jwt, "apps", **{"filter[bundleId]": APP}):
        missing.append(f"the app record with bundle ID {APP}")
    if missing:
        sys.exit("Not in the Apple account yet:\n" + "\n".join(f"  - {m}" for m in missing))
    return team


def sign(archive: pathlib.Path, team: str, build: str) -> None:
    """An ad-hoc signature that carries the entitlements: the export reads them
    from it and signs again for the App Store."""
    app = next((archive / "Products/Applications").glob("*.app"))
    keychain = f"{team}.app.sandiq.shared"
    entitlements = {
        "com.apple.developer.authentication-services.autofill-credential-provider": True,
        "com.apple.security.application-groups": [GROUP],
        "keychain-access-groups": [keychain],
    }
    with tempfile.NamedTemporaryFile(suffix=".plist") as file:
        plistlib.dump(entitlements, file)
        file.flush()
        # what is inside is signed first
        for bundle in (app / "PlugIns/AutoFill.appex", app):
            info = bundle / "Info.plist"
            values = plistlib.loads(info.read_bytes())
            values["SandiqKeychainGroup"] = keychain
            values["CFBundleVersion"] = build
            info.write_bytes(plistlib.dumps(values, fmt=plistlib.FMT_BINARY))
            subprocess.run(["codesign", "--force", "--sign", "-", "--entitlements", file.name, bundle], check=True)
    info = archive / "Info.plist"
    values = plistlib.loads(info.read_bytes())
    values["ApplicationProperties"].update(CFBundleVersion=build, Team=team)
    info.write_bytes(plistlib.dumps(values))


def upload(archive: pathlib.Path, team: str, key_file: str) -> None:
    options = {
        "method": "app-store-connect",
        "destination": "upload",
        "teamID": team,
        "signingStyle": "automatic",
        "manageAppVersionAndBuildNumber": False,
        # for the owner's own phones; such a build can't go to the App Store
        "testFlightInternalTestingOnly": True,
    }
    with tempfile.TemporaryDirectory() as folder:
        plist = pathlib.Path(folder) / "options.plist"
        plist.write_bytes(plistlib.dumps(options))
        subprocess.run(
            ["xcodebuild", "-exportArchive", "-archivePath", archive, "-exportPath", f"{folder}/out", "-exportOptionsPlist", plist,
             "-allowProvisioningUpdates", "-authenticationKeyPath", key_file, "-authenticationKeyID", os.environ["ASC_KEY_ID"],
             "-authenticationKeyIssuerID", os.environ["ASC_ISSUER_ID"]],
            check=True)


def main() -> None:
    archive, build = pathlib.Path(sys.argv[1]).resolve(), sys.argv[2]
    if sys.argv[3:4] == ["--dry-run"]:
        return sign(archive, sys.argv[4], build)
    absent = [name for name in ("ASC_KEY_ID", "ASC_ISSUER_ID", "ASC_KEY_P8") if not os.environ.get(name, "").strip()]
    if len(absent) == 3 and os.environ.get("GITHUB_EVENT_NAME") == "push" and os.environ.get("GITHUB_REF") == "refs/heads/main":
        # a copy of the repository, or no Apple account yet: main stays green
        return print("::notice::No Apple key in the repository secrets: nothing sent to TestFlight")
    if absent:
        sys.exit("No repository secret " + ", ".join(absent))
    for name in ("ASC_KEY_ID", "ASC_ISSUER_ID"):
        os.environ[name] = os.environ[name].strip()
    with tempfile.TemporaryDirectory() as folder:
        key = pathlib.Path(folder) / "key.p8"
        key.touch(mode=0o600)
        key.write_text(os.environ.pop("ASC_KEY_P8").strip() + "\n")
        team = check_account(token(str(key)))
        sign(archive, team, build)
        upload(archive, team, str(key))


main()
