"""Exercise the sound dialog with a disposable profile and null audio.

Optional --captures-dir writes screenshots of the actual QML controls.
No personal profile or audio output is used.
"""
import argparse
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
FIXTURE = r"""
    function soundNamed(item,name) {
        if(item.objectName===name)return item
        for(const child of item.children) {
            const found=soundNamed(child,name)
            if(found)return found
        }
        return null
    }
    function soundCheck(ok,label){
        if(!ok){console.error("SOUND_FAILURE",label);Qt.quit()}
    }
    function soundShot(name){
        if(!backend.state.captureSoundDir)return
        equalizer.item.contentItem.parent.grabToImage(i=>i.saveToFile(backend.state.captureSoundDir+"/"+name+".png"))
    }
    Timer {
        interval:250;running:true;repeat:true
        property int step:0
        property int ticks:0
        onTriggered:{
            if(++ticks>90){console.error("SOUND_FAILURE timeout",step);Qt.quit();return}
            const d=equalizer.item
            switch(step) {
            case 0:
                window.width=1000;window.height=850
                backend.command("settings")
                break
            case 1:
                if(!vm.eqProfiles)return
                window.openEqualizer()
                break
            case 2:
                soundCheck(d.page===0 && !d.eqDetails && !d.managing,"simple initial view")
                soundCheck(!soundNamed(d.contentItem,"normalizeAudio"),"normalization control belongs to its tab")
                soundCheck(!d.eq.normalize,"normalization starts disabled")
                soundShot("equalizer-wide")
                break
            case 3:
                soundNamed(d.contentItem,"soundNormalizationTab").click()
                break
            case 4:
                soundCheck(d.page===1 && !d.normDetails,"normalization tab")
                soundNamed(d.contentItem,"normalizeAudio").click()
                break
            case 5:
                if(!vm.eqProfiles.slots[0].normalize)return
                soundCheck(!vm.eqError,"normalization saved")
                soundShot("normalization-wide")
                break
            case 6:
                soundNamed(d.contentItem,"normDetails").click()
                break
            case 7:
                soundCheck(d.normDetails,"fine tuning opens")
                soundShot("normalization-details")
                d.update(e=>{e.target_lufs=-18;e.max_gain=6})
                break
            case 8:
                if(vm.eqProfiles.slots[0].target_lufs!==-18)return
                soundCheck(vm.eqProfiles.slots[0].max_gain===6,"fine tuning persisted")
                soundNamed(d.contentItem,"soundProfiles").click()
                break
            case 9:
                soundCheck(d.managing,"profiles opens")
                d.update((e,b,p)=>p.slot=1)
                break
            case 10:
                if(vm.eqProfiles.slot!==1)return
                soundCheck(!d.eq.normalize,"A/B isolation")
                d.update((e,b,p)=>p.slot=0)
                break
            case 11:
                if(vm.eqProfiles.slot!==0)return
                soundCheck(d.eq.normalize && d.eq.target_lufs===-18,"A/B restores settings")
                d.close()
                break
            case 12:
                window.width=440;window.height=710
                window.openEqualizer()
                break
            case 13:
                soundCheck(!d.managing && !d.normDetails && !d.eqDetails,"reopen hides details")
                soundCheck(d.eq.normalize && d.eq.max_gain===6,"reopen preserves settings")
                soundShot("normalization-narrow")
                break
            case 14:
                d.switchPage(0)
                soundNamed(d.contentItem,"eqDetails").click()
                break
            case 15:
                soundCheck(d.eqDetails,"EQ advanced controls opens")
                soundNamed(d.contentItem,"eqFlat").click()
                break
            case 16:
                if(!vm.eqProfiles.slots[0].enabled)return
                soundCheck(d.eq.normalize && d.eq.max_gain===6,"EQ reset preserves normalization")
                soundShot("equalizer-advanced-narrow")
                break
            case 17:
                backend.command("language",{code:"en"})
                break
            case 18:
                soundShot("equalizer-english")
                break
            case 19:
                window.width=420;window.height=440
                d.switchPage(1)
                d.normDetails=true
                break
            case 20:
                soundCheck(d.height<=window.height,"small window fit")
                soundShot("normalization-small")
                break
            case 21:
                soundNamed(d.contentItem,"soundProfiles").forceActiveFocus()
                break
            case 22:
                console.log("SOUND_DONE")
                Qt.quit()
            }
            step++
        }
    }
}
"""


def run(binary, captures=None, fixture=FIXTURE):
    with tempfile.TemporaryDirectory(prefix="neisora-sound-") as tmp:
        root = Path(tmp)
        runtime = root / "run"
        runtime.mkdir(mode=0o700)
        qml = root / "qml"
        shutil.copytree(ROOT / "src-tauri/crates/qt-shell/qml", qml)
        main = qml / "Main.qml"
        code = main.read_text().rstrip()
        assert code.endswith("}")
        fixture = str(fixture)
        if captures:
            # Inject a local test-only path, without adding IPC capabilities.
            import json
            fixture = fixture.replace('if(!backend.state.captureSoundDir)return', '')
            fixture = fixture.replace('backend.state.captureSoundDir', json.dumps(str(captures)))
        main.write_text(code[:-1] + fixture)
        env = os.environ.copy()
        for key in ("DISPLAY", "WAYLAND_DISPLAY", "DBUS_SESSION_BUS_ADDRESS",
                    "HYPRLAND_INSTANCE_SIGNATURE", "PULSE_SERVER", "XDG_CONFIG_DIRS"):
            env.pop(key, None)
        env.update(HOME=str(root), XDG_CONFIG_HOME=str(root/"config"),
                   XDG_DATA_HOME=str(root/"data"), XDG_CACHE_HOME=str(root/"cache"),
                   XDG_RUNTIME_DIR=str(runtime), XDG_STATE_HOME=str(root/"state"),
                   QT_QPA_PLATFORM="offscreen", QT_QUICK_BACKEND="software",
                   QT_FORCE_STDERR_LOGGING="1", NO_AT_BRIDGE="1",
                   VESPER_MPV_AO="null", PULSE_SERVER="unix:"+str(runtime/"unused"),
                   HTTPS_PROXY="http://127.0.0.1:1", https_proxy="http://127.0.0.1:1",
                   ALL_PROXY="http://127.0.0.1:1", NO_PROXY="", no_proxy="")
        bus = root / "bus.xml"
        bus.write_text(f'<busconfig><type>session</type><listen>unix:tmpdir={runtime}</listen>'
                       '<policy context="default"><allow send_destination="*" eavesdrop="true"/>'
                       '<allow eavesdrop="true"/><allow own="*"/></policy></busconfig>')
        result = subprocess.run(["dbus-run-session", "--config-file="+str(bus), "--",
                                 str(binary), "--qml-dir", str(qml)],
                                env=env, capture_output=True, timeout=30)
        log = (result.stdout+result.stderr).decode(errors="replace")
        assert result.returncode == 0 and "SOUND_DONE" in log, log[-5000:]
        for error in ("SOUND_FAILURE", "TypeError", "ReferenceError", "Binding loop", "Cannot open:"):
            assert error not in log, log[-5000:]
        print("Sound tabs, fine tuning, A/B isolation, reset and responsive layouts passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--captures-dir", type=Path)
    args = parser.parse_args()
    if args.captures_dir:
        args.captures_dir.mkdir(parents=True, exist_ok=True)
    run(args.binary.resolve(strict=True),
        args.captures_dir.resolve() if args.captures_dir else None)
