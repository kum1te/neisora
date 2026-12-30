"""Exercise the actual update helper against signed disposable applications.

Requires the maintainer's Ed25519 key matching update-key.pub. The key stays
outside the source tree. Fixtures are temporary, never published, and contain
no Google session or user music. Linux only. --player also tests real Qt startup.
"""
import argparse
import hashlib
import io
import json
import os
from pathlib import Path
import signal
import subprocess
import tarfile
import tempfile
import time

ROOT=Path(__file__).resolve().parents[1]
parser=argparse.ArgumentParser(description=__doc__)
parser.add_argument("helper",type=Path)
parser.add_argument("--key",required=True,type=Path)
parser.add_argument("--player",type=Path)
args=parser.parse_args()
args.helper=args.helper.resolve(strict=True)
args.key=args.key.resolve(strict=True)
if args.player:args.player=args.player.resolve(strict=True)
assert os.name=="posix"
version="2.1.0-alpha.3"
prefix="neisora-"+version
filename=prefix+"-linux-x64-portable.tar.gz"

def write(path,data,executable=False):
    path.parent.mkdir(parents=True,exist_ok=True)
    path.write_bytes(data if isinstance(data,bytes) else data.encode())
    if executable:path.chmod(0o755)

with tempfile.TemporaryDirectory(prefix="neisora-update-contract-") as tmp:
    root=Path(tmp)
    env=os.environ.copy()
    for key in ["DISPLAY","WAYLAND_DISPLAY","DBUS_SESSION_BUS_ADDRESS","HYPRLAND_INSTANCE_SIGNATURE",
                "LD_LIBRARY_PATH","QT_PLUGIN_PATH","QML_IMPORT_PATH","QML2_IMPORT_PATH"]:
        env.pop(key,None)
    env.update(HOME=str(root/"home"),XDG_CONFIG_HOME=str(root/"config"),
               XDG_DATA_HOME=str(root/"data"),XDG_CACHE_HOME=str(root/"cache"),
               XDG_STATE_HOME=str(root/"state"),XDG_RUNTIME_DIR=str(root/"runtime"),
               QT_QPA_PLATFORM="offscreen",QT_QUICK_BACKEND="software",
               VESPER_MPV_AO="null",PULSE_SERVER="unix:"+str(root/"noaudio"),
               HTTPS_PROXY="http://127.0.0.1:1",https_proxy="http://127.0.0.1:1",
               ALL_PROXY="http://127.0.0.1:1",NO_PROXY="",no_proxy="")
    (root/"runtime").mkdir(mode=0o700)
    profile=root/"config/local.kumite.vesper"
    profile.mkdir(parents=True,mode=0o700)
    for index,mode in enumerate(["success","failed-start","corrupt","traversal","symlink"]+(["qt"] if args.player else [])):
        target=root/("application-"+mode)
        target.mkdir()
        write(target/"version","old")
        write(target/"neisora","#!/bin/sh\nexit 0\n",True)
        directory=profile/"updates"/("job-test"+str(index)+"abc")
        directory.mkdir(parents=True,mode=0o700)
        package=directory/filename
        with tarfile.open(package,"w:gz",compresslevel=1) as archive:
            def entry(name,data,executable=False):
                info=tarfile.TarInfo(prefix+"/"+name)
                info.size=len(data)
                info.mode=0o755 if executable else 0o644
                archive.addfile(info,io.BytesIO(data))
            entry("version",b"new")
            entry("padding.bin",os.urandom(2048))
            entry("neisora-install.json",b'{"schema":1,"package":"linux_portable"}')
            if mode=="qt":
                assert subprocess.check_output([args.player,"--version"]).decode().strip().endswith(version)
                # The wrapper records only its disposable child PID for cleanup.
                script=f'#!/bin/sh\necho $$ > "{directory}/child-pid"\nexec "$(dirname "$0")/neisora-qt" --production-profile "$@"\n'
                entry("neisora",script.encode(),True)
                with args.player.open("rb") as binary:
                    info=tarfile.TarInfo(prefix+"/neisora-qt")
                    info.size=args.player.stat().st_size;info.mode=0o755
                    archive.addfile(info,binary)
            else:
                script=("#!/bin/sh\nexit 17\n" if mode=="failed-start" else
                        f'#!/bin/sh\nprintf ready > "{directory}/ready"\nexit 0\n')
                entry("neisora",script.encode(),True)
            if mode=="traversal":
                entry("../../outside",b"must never be written")
            if mode=="symlink":
                link=tarfile.TarInfo(prefix+"/outside-link")
                link.type=tarfile.SYMTYPE
                link.linkname=str(root/"outside")
                archive.addfile(link)
        digest=hashlib.file_digest(package.open("rb"),"sha256").hexdigest()
        size=package.stat().st_size
        # The production verifier accepts actual Ed25519 signatures only.
        signing=subprocess.run(["python3",ROOT/"tools/sign-update.py","--version",version,"--key",args.key,
                        "--output",directory/"manifest.json",package],capture_output=True)
        assert signing.returncode==0,signing.stderr.decode()
        if mode=="corrupt":
            with package.open("ab") as file:file.write(b"changed")
        parent=subprocess.Popen(["/bin/sleep","30"] if mode=="qt" else ["/bin/true"])
        if mode!="qt":parent.wait()  # No unrelated process is touched.
        job=dict(schema=1,target=dict(package="linux_portable",path=str(target)),
                 available=dict(version=version,page=f"https://github.com/kum1te/neisora/releases/tag/v{version}",
                                notes="",filename=filename,url=f"https://github.com/kum1te/neisora/releases/download/v{version}/{filename}",
                                size=size,sha256=digest),parent=parent.pid)
        write(directory/"job.json",json.dumps(job))
        try:
            if mode=="qt":
                installer=subprocess.Popen([args.helper,"--job",directory/"job.json"],env=env,
                                           stdout=subprocess.PIPE,stderr=subprocess.PIPE)
                try:
                    deadline=time.monotonic()+15
                    while not (directory/"helper-ready").exists() and time.monotonic()<deadline:
                        time.sleep(.025)
                    assert (directory/"helper-ready").exists(),"helper did not acquire the update guard"
                    manual=subprocess.run([args.player,"--production-profile"],env=env,capture_output=True,timeout=5)
                    assert manual.returncode==0 and not (directory/"ready").exists(),"manual launch interrupted installation"
                    parent.terminate();parent.wait()
                    output,errors=installer.communicate(timeout=60)
                    result=subprocess.CompletedProcess(installer.args,installer.returncode,output,errors)
                finally:
                    if parent.poll() is None:parent.terminate();parent.wait()
                    if installer.poll() is None:installer.kill();installer.wait()
            else:
                result=subprocess.run([args.helper,"--job",directory/"job.json"],env=env,
                                      capture_output=True,timeout=60)
            state=json.loads((profile/"update-result.json").read_text())["state"]
            if mode in ["success","qt"]:
                assert result.returncode==0 and state=="updated",(mode,result.stderr,state)
                assert (target/"version").read_text()=="new"
            else:
                assert (target/"version").read_text()=="old",(mode,"old installation was changed")
                assert state==("rolled_back" if mode=="failed-start" else "failed"),(mode,state)
            assert not (root/"outside").exists()
            print(mode,"PASS",flush=True)
        finally:
            pidfile=directory/"child-pid"
            if pidfile.exists():
                pid=int(pidfile.read_text())
                try:os.kill(pid,signal.SIGTERM)
                except ProcessLookupError:pass
                for _ in range(30):
                    if not (profile/"qt-shell.lock").exists():break
                    time.sleep(.1)
            for path in [profile/"update-result.json"]:
                path.unlink(missing_ok=True)
