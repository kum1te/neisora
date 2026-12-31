"""Check responsive layouts and shutdown during pending requests in a disposable Linux profile."""
import argparse
import json
import os
from pathlib import Path
import shutil
import socket
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
TIMERS = """
    Timer {
        interval: 120
        running: true
        onTriggered: {
            backend.command("search", {query: "test"})
            backend.command("settings")
            window.queueOpen = true
        }
    }
    Timer {
        interval: 300
        running: true
        onTriggered: {
            window.openEqualizer()
            statsDialog.open()
            window.expanded = true
        }
    }
    Timer {
        interval: DELAY_MS
        running: true
        onTriggered: { console.log("NEISORA_EXIT_CHECK"); Qt.quit() }
    }
}
"""


LAYOUT = """
    function named(item, name) {
        if(item.objectName===name)return item
        for(const child of item.children) {
            const found=named(child,name)
            if(found)return found
        }
        return null
    }
    function check(ok, label) {
        if(!ok) {
            console.error("NEISORA_LAYOUT_FAILURE", label, window.width, window.height)
            Qt.quit()
        }
    }
    Timer {
        property int step:0
        property var sizes:[[420,440],[541,540],[760,590],[768,600],[980,640],[1001,690],[1360,860]]
        interval:120
        running:true
        repeat:true
        onTriggered:{
            const index=Math.floor(step/4)
            const phase=step++%4
            if(index===sizes.length) {
                if(phase===0) {
                    sleepDialog.open()
                } else {
                    const minutes=named(sleepDialog.item.contentItem,"sleepMinutes")
                    check(minutes && minutes.value===30,"timer initial value")
                    minutes.increase()
                    check(minutes.value===31,"timer step")
                    console.log("NEISORA_LAYOUT_DONE")
                    Qt.quit()
                }
                return
            }
            if(phase===0) {
                const cards=named(feed,"shelfCards-0")
                check(cards && cards.count===24,"synthetic shelf loaded")
                if(cards) cards.contentX=cards.originX+cards.pitch
                window.width=sizes[index][0]
                window.height=sizes[index][1]
                backend.command("language",{code:index%2 ? "en" : "ru"})
                window.expanded=true
            } else if(phase===1) {
                const play=named(expandedView,"expandedPlayToggle")
                const row=named(expandedView,"expandedTransport")
                check(play && play.visible && play.width===play.height && play.width>=44,"play circle")
                check(row.width<=row.parent.width+1,"transport fits")
                for(const button of row.children) {
                    if(button.visible) check(Math.abs(button.y+button.height/2-row.height/2)<=1,"single row")
                }
                window.expanded=false
                window.queueOpen=true
            } else if(phase===2) {
                check(sidebarBottom.y>=0 && sidebarBottom.y+sidebarBottom.height<=sidebar.height,"settings visible")
                check(window.queueOverlay===(window.width<=768),"queue layout")
                search.text="neisora"
                window.focusSearch()
            } else {
                check(search.selectedText==="neisora" && !window.queueOverlay,"search focus")
                searchClear.click()
                check(!search.text && !searchClear.visible,"clear search")
                window.queueOpen=false
            }
        }
    }
}
"""


NORMALIZATION = """
    Timer {
        interval:120;running:true;repeat:true
        property int phase:0
        property int ticks:0
        property real initialVolume:0
        onTriggered:{
            if(++ticks>85){Qt.quit();return}
            switch(phase){
            case 0: backend.command("settings");break
            case 1:
                if(!vm.eqProfiles)return
                if(vm.eqProfiles.slots[0].normalize){Qt.quit();return}
                window.openEqualizer()
                backend.command("smoke-play")
                break
            case 2:
                if(!vm.active || vm.position<0.25)return
                initialVolume=vm.volume
                equalizer.item.update(e=>e.normalize=true)
                break
            case 3:
                if(!vm.eqProfiles.slots[0].normalize || !vm.active || vm.position<1.0)return
                if(vm.eqError || initialVolume!==vm.volume){Qt.quit();return}
                equalizer.item.update(e=>e.normalize=false)
                break
            case 4:
                if(vm.eqProfiles.slots[0].normalize || !vm.active || vm.position<1.5)return
                if(!vm.eqError && initialVolume===vm.volume)console.log("NEISORA_NORMALIZATION_DONE")
                Qt.quit()
            }
            phase++
        }
    }
}
"""


# The smoke queue has three intentional occurrences of the same synthetic WAV.
# Run before the built-in capture sequence and with external connections disabled.
BLOCKING = """
    Timer {
        interval:100
        running:true
        repeat:true
        property int phase:0
        property int ticks:0
        onTriggered:{
            if(++ticks>100){Qt.quit();return}
            switch(phase){
            case 0:
                backend.command("smoke-play")
                break
            case 1:
                if(!vm.active || vm.position<0.25)return
                backend.command("ban-track",{key:"current",generation:vm.playbackGeneration})
                break
            case 2:
                if(vm.active || vm.queueIndex!==2 || !vm.bans?.entries.length)return
                backend.command("toggle")
                break
            case 3:
                if(vm.resolving || vm.queueLoading)return
                if(vm.active){Qt.quit();return}
                backend.command("enable-bans",{enabled:false})
                break
            case 4:
                if(vm.bans.enabled)return
                backend.command("toggle")
                break
            case 5:
                if(!vm.active || vm.position<0.25)return
                backend.command("enable-bans",{enabled:true})
                break
            case 6:
                if(vm.active || !vm.bans.enabled)return
                backend.command("unban-track",{id:vm.bans.entries[0].id})
                break
            case 7:
                if(vm.bans.entries.length)return
                backend.command("export-diagnostics")
                break
            default:
                if(!vm.notice)return
                console.log("NEISORA_BLOCKING_DONE")
                Qt.quit()
            }
            phase++
        }
    }
}
"""


def run(binary, root):
    runtime = root / 'run'
    runtime.mkdir(mode=0o700)
    env = os.environ.copy()
    for key in ('DISPLAY', 'WAYLAND_DISPLAY', 'HYPRLAND_INSTANCE_SIGNATURE',
                'DBUS_SESSION_BUS_ADDRESS', 'PULSE_SERVER', 'XDG_CONFIG_DIRS'):
        env.pop(key, None)
    env.update(HOME=str(root), XDG_CONFIG_HOME=str(root / 'config'),
               XDG_CACHE_HOME=str(root / 'cache'), XDG_RUNTIME_DIR=str(runtime),
               XDG_DATA_HOME=str(root / 'data'), XDG_STATE_HOME=str(root / 'state'),
               QT_QPA_PLATFORM='offscreen', QT_QUICK_BACKEND='software',
               VESPER_MPV_AO='null', PULSE_SERVER='unix:' + str(runtime / 'unused'),
               QT_FORCE_STDERR_LOGGING='1', NO_AT_BRIDGE='1')
    bus = root / 'bus.xml'
    bus.write_text(f"""<busconfig><type>session</type><listen>unix:tmpdir={runtime}</listen>
    <policy context="default"><allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/><allow own="*"/></policy></busconfig>""")
    qml = root / 'qml'
    shutil.copytree(ROOT / 'src-tauri/crates/qt-shell/qml', qml)
    main = qml / 'Main.qml'
    template = main.read_text().rstrip()
    assert template.endswith('}')
    cmd = ['dbus-run-session', '--config-file=' + str(bus), '--', binary, '--qml-dir', qml]
    result = subprocess.run([*cmd, '--production-profile'], env=env, capture_output=True, timeout=5)
    assert result.returncode and not (root / 'config/local.kumite.vesper').exists()
    main.write_text(template[:-1] + LAYOUT)
    isolated = dict(env, https_proxy='http://127.0.0.1:1', HTTPS_PROXY='http://127.0.0.1:1',
                    ALL_PROXY='http://127.0.0.1:1', no_proxy='', NO_PROXY='')
    # Populate a scrollable shelf even when the disposable player has no network.
    # Hiding this shelf at a nonzero offset used to crash Qt 6.10 in model().
    feed = qml / 'FeedView.qml'
    original = feed.read_text()
    populated = original.replace('model:backend.feed', 'model:1').replace(
        'required property var track', 'property var track:({data:{title:"Test",cards:true,'
        'items:Array.from({length:24},(_,i)=>({title:"Song "+i,kind:"song",key:"test"+i}))}})', 1)
    populated = populated.replace('visible:feed.hasFeed\n                width:feed.width;height:visible',
                                  'visible:true\n                width:feed.width;height:visible')
    feed.write_text(populated)
    layout = subprocess.run(cmd, env=isolated, capture_output=True, timeout=12)
    feed.write_text(original)
    assert layout.returncode == 0 and b'NEISORA_LAYOUT_DONE' in layout.stderr, layout.stderr[-1200:]
    for failure in (b'NEISORA_LAYOUT_FAILURE', b'Binding loop', b'TypeError', b'ReferenceError',
                    b'items in the process of being created', b'objects in the process of being created'):
        assert failure not in layout.stderr, layout.stderr[-1200:]
    print('Layout, search and sleep dialog checks passed')
    main.write_text(template[:-1] + NORMALIZATION)
    normalization = subprocess.run([*cmd, '--capture-dir', root / 'captures'], env=isolated,
                                   capture_output=True, timeout=14)
    assert normalization.returncode == 0 and b'NEISORA_NORMALIZATION_DONE' in normalization.stderr, normalization.stderr[-1200:]
    print('Live normalization toggle and volume preservation passed')
    downloads = root / 'Downloads'
    downloads.mkdir(exist_ok=True)
    (root / 'config/user-dirs.dirs').write_text('XDG_DOWNLOAD_DIR="$HOME/Downloads"\n')
    main.write_text(template[:-1] + BLOCKING)
    blocking = subprocess.run([*cmd, '--capture-dir', root / 'captures'], env=isolated,
                              capture_output=True, timeout=14)
    assert blocking.returncode == 0 and b'NEISORA_BLOCKING_DONE' in blocking.stderr, blocking.stderr[-1200:]
    report, = downloads.glob('neisora-*.json')
    contents = report.read_text()
    assert json.loads(contents)['schema'] == 3
    assert all(value not in contents for value in ('smoke.wav', 'local:', str(root), 'https://'))
    print('Blocked repeats, temporary disable, re-enable, removal and JSON export passed')
    main.write_text(template[:-1] + BLOCKING.replace(
        'backend.command("ban-track",{key:"current",generation:vm.playbackGeneration})',
        'backend.command("ban-artist",{key:"current",artist:vm.current.artists[0],generation:vm.playbackGeneration})'))
    artist = subprocess.run([*cmd, '--capture-dir', root / 'captures'], env=isolated,
                            capture_output=True, timeout=14)
    assert artist.returncode == 0 and b'NEISORA_BLOCKING_DONE' in artist.stderr, artist.stderr[-1200:]
    print('Artist exclusion through the native queue passed')
    for index in range(10):
        main.write_text(template[:-1] + TIMERS.replace('DELAY_MS', str(305 + 26 * index)))
        with socket.socket() as proxy:
            proxy.bind(('127.0.0.1', 0))
            proxy.listen()
            proxy.settimeout(4)
            url = f'http://127.0.0.1:{proxy.getsockname()[1]}'
            env.update(https_proxy=url, HTTPS_PROXY=url, ALL_PROXY=url,
                       no_proxy='localhost,127.0.0.1', NO_PROXY='localhost,127.0.0.1')
            start = time.monotonic()
            with subprocess.Popen(cmd, env=env, stdout=subprocess.DEVNULL,
                                  stderr=subprocess.PIPE, start_new_session=True) as proc:
                try:
                    # Hold the connection open until the UI closes itself.
                    with proxy.accept()[0]:
                        _, log = proc.communicate(timeout=5)
                finally:
                    if proc.poll() is None:
                        os.killpg(proc.pid, 9)
            assert proc.returncode == 0 and b'NEISORA_EXIT_CHECK' in log
            assert not any((root / 'config').rglob('*.sock'))
            assert b'in the process of being created' not in log
            print(f'Close {index+1}/10 passed in {time.monotonic()-start:.2f}s')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('binary', type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix='neisora-exit-', dir='/tmp') as tmp:
        run(args.binary.resolve(strict=True), Path(tmp))
