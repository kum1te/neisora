"""Sign final release packages using a maintainer's offline Ed25519 key.

The private key must stay outside the source tree. Publish update-manifest.json
alongside the exact packages used here. Never rebuild a package after signing.
"""
import argparse
import base64
import hashlib
import json
from pathlib import Path
import re
import subprocess
import tempfile

parser=argparse.ArgumentParser(description=__doc__)
parser.add_argument("--version",required=True)
parser.add_argument("--key",required=True,type=Path)
parser.add_argument("--output",required=True,type=Path)
parser.add_argument("packages",nargs="+",type=Path)
args=parser.parse_args()
assert re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+(?:-[A-Za-z0-9.-]+)?",args.version),"Invalid release version"
root=Path(__file__).resolve().parents[1]
assert not args.key.resolve().is_relative_to(root),"Keep the private key outside the source tree"
suffixes=["linux-x64.AppImage","linux-x64-portable.tar.gz","windows-x64-setup.exe","windows-x64-portable.zip","macos-arm64.dmg"]
allowed={f"neisora-{args.version}-{suffix}" for suffix in suffixes}
files=[]
for package in args.packages:
    assert package.name in allowed,"Unexpected package filename"
    allowed.remove(package.name)
    size=package.stat().st_size
    assert 1024<=size<=2*1024**3,"Invalid package size"
    with package.open("rb") as f:digest=hashlib.file_digest(f,"sha256").hexdigest()
    files.append(dict(name=package.name,size=size,sha256=digest))
payload=json.dumps(dict(schema=1,version=args.version,files=sorted(files,key=lambda f:f["name"])),separators=(",",":"),ensure_ascii=True).encode()
with tempfile.TemporaryDirectory(prefix="neisora-update-sign-") as tmp:
    directory=Path(tmp)
    (directory/"payload").write_bytes(payload)
    subprocess.run(["openssl","pkeyutl","-sign","-rawin","-inkey",str(args.key),
                    "-in",str(directory/"payload"),"-out",str(directory/"signature")],check=True)
    public=subprocess.check_output(["openssl","pkey","-in",str(args.key),"-pubout","-outform","DER"])
    assert len(public)==44 and public[-32:]==(root/"src-tauri/crates/app-core/src/update-key.pub").read_bytes(),"Signing key does not match the application"
    signature=(directory/"signature").read_bytes()
    assert len(signature)==64
envelope=dict(payload=base64.b64encode(payload).decode("ascii"),signature=base64.b64encode(signature).decode("ascii"))
args.output.parent.mkdir(parents=True,exist_ok=True)
args.output.write_text(json.dumps(envelope,indent=2)+"\n")
print(f"Signed {len(files)} packages for {args.version}")
