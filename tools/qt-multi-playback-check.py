"""Run two native Qt/libmpv clients with disposable profiles and synthetic audio.

Requires a development build with neisora-qt/ui-fixtures. The default run uses only
loopback; an explicit external launcher can select real networking. No provider
account, media URL or real music is involved. Invitations stay in memory
and private temporary fixtures and are excluded from diagnostics.
"""
import argparse
import json
import math
import os
from pathlib import Path
import selectors
import shutil
import struct
import subprocess
import tempfile
import time
import wave

ROOT=Path(__file__).resolve().parents[1]
FIXTURE=r'''
    property string fixtureRole:__ROLE__
    property int fixtureSequence:-1
    property bool fixtureInvited:false
    Timer {
        interval:150;running:true;repeat:true
        onTriggered:{
            const xhr=new XMLHttpRequest()
            xhr.open("GET",__COMMAND__,false);xhr.send()
            let request
            try {request=JSON.parse(xhr.responseText)}catch(e){return}
            const command=request[window.fixtureRole]
            if(request.sequence!==window.fixtureSequence) {
                window.fixtureSequence=request.sequence
                if(command==="prepare") {
                    backend.command("volume",{value:window.fixtureRole==="host" ? 73 : 41})
                    backend.command("multi-fixture-play",{number:window.fixtureRole==="host" ? 1 : 3})
                } else if(command==="personal-pause") {
                    backend.command("toggle")
                    backend.command("seek",{value:6,generation:String(vm.playbackGeneration)})
                } else if(command==="host") backend.command("multi-host",{name:"Synthetic host"})
                else if(command==="join") backend.command("multi-join",{name:"Synthetic guest",invitation:request.invitation})
                else if(command==="pause" || command==="resume") backend.command("toggle")
                else if(command==="seek") backend.command("seek",{value:12,generation:String(vm.playbackGeneration)})
                else if(command==="track") backend.command("multi-fixture-play",{number:2})
                else if(command==="attempt-control") {
                    backend.command("next")
                    backend.command("seek",{value:25,generation:String(vm.playbackGeneration)})
                    backend.command("toggle")
                } else if(command==="hold") backend.command("multi-fixture-hold")
                else if(command==="disconnect") backend.command("multi-fixture-disconnect")
                else if(command==="ban") backend.command("ban-artist",{key:"current",artist:"Synthetic fixture",generation:String(vm.playbackGeneration)})
                else if(command==="unban") {backend.command("enable-bans",{enabled:false});backend.command("multi-resync")}
                else if(command==="sleep") backend.command("sleep",{mode:"minutes",minutes:1})
                else if(command==="repeat") backend.command("repeat-mode",{mode:"one"})
                else if(command==="resync") backend.command("multi-resync")
                else if(command==="leave") backend.command("multi-leave")
                else if(command==="quit") {Qt.quit();return}
            }
            if(window.fixtureRole==="host" && vm.multi?.invite && !window.fixtureInvited) {
                window.fixtureInvited=true
                console.log("NEI_MULTI_INVITE",vm.multi.invite)
            }
            console.log("NEI_MULTI_STATE",JSON.stringify({
                sequence:window.fixtureSequence,id:vm.current?.id || "",generation:vm.playbackGeneration,
                position:vm.position || 0,volume:vm.volume,paused:!!vm.paused,active:!!vm.active,buffering:!!vm.buffering,
                role:vm.multi?.role || "idle",connected:!!vm.multi?.connected,route:vm.multi?.route || "unknown",
                members:vm.multi?.members?.length || 0,error:vm.multi?.error || "",
                holding:!!vm.fixtureTransitionHeld,resolving:!!vm.resolving,suspended:!!vm.multi?.suspended
            }))
        }
    }
}
'''

def launch_peer(binary,profile,role,commands,audio,loopback=True):
    profile.mkdir()
    runtime=profile/'run';runtime.mkdir(mode=0o700)
    qml=profile/'qml';shutil.copytree(ROOT/'src-tauri/crates/qt-shell/qml',qml)
    main=qml/'Main.qml';code=main.read_text().rstrip()
    fixture=FIXTURE.replace('__ROLE__',json.dumps(role)).replace('__COMMAND__',json.dumps(commands.as_uri()))
    main.write_text(code[:-1]+fixture)
    env=os.environ.copy()
    for key in ('DISPLAY','WAYLAND_DISPLAY','DBUS_SESSION_BUS_ADDRESS','HYPRLAND_INSTANCE_SIGNATURE','PULSE_SERVER','XDG_CONFIG_DIRS'):
        env.pop(key,None)
    env.update(HOME=str(profile),XDG_CONFIG_HOME=str(profile/'config'),
               XDG_DATA_HOME=str(profile/'data'),XDG_CACHE_HOME=str(profile/'cache'),
               XDG_STATE_HOME=str(profile/'state'),XDG_RUNTIME_DIR=str(runtime),
               QT_QPA_PLATFORM='offscreen',QT_QUICK_BACKEND='software',VESPER_MPV_AO='null',
               PULSE_SERVER='unix:'+str(runtime/'unused'),QT_FORCE_STDERR_LOGGING='1',
               QML_XHR_ALLOW_FILE_READ='1',NO_AT_BRIDGE='1',
               HTTPS_PROXY='http://127.0.0.1:1',https_proxy='http://127.0.0.1:1',
               ALL_PROXY='http://127.0.0.1:1',NO_PROXY='',no_proxy='')
    # Provider HTTP stays blocked. iroh's explicit relay transport uses no
    # environment proxy and exchanges only these synthetic room commands.
    bus=profile/'bus.xml'
    bus.write_text(f'<busconfig><type>session</type><listen>unix:tmpdir={runtime}</listen>'
                   '<policy context="default"><allow send_destination="*" eavesdrop="true"/>'
                   '<allow eavesdrop="true"/><allow own="*"/></policy></busconfig>')
    proc=subprocess.Popen(['dbus-run-session','--config-file='+str(bus),'--',str(binary),*(['--multi-fixture-loopback'] if loopback else []),
                           '--qml-dir',str(qml),'--multi-fixture-audio',str(audio)],
                          env=env,stdout=subprocess.DEVNULL,stderr=subprocess.PIPE,text=True,
                          start_new_session=True)
    return proc


def run(binary,root,check_sleep=False,remote_launch=None,external=False,report=None,sample_sync=False):
    outcome={"schema":1,"passed":False,"external":external,"checks":[],"maxVerifiedSkewSeconds":0.0}
    commands=root/'commands.json'
    commands.write_text('{"sequence":0,"host":"prepare","guest":"prepare"}')
    commands.chmod(0o600)
    audio=root/'tone.wav'
    with wave.open(str(audio),'wb') as f:
        f.setparams((1,2,24000,0,'NONE','not compressed'))
        f.writeframes(b''.join(struct.pack('<h',int(700*math.sin(2*math.pi*440*i/24000))) for i in range(24000*30)))
    selector=selectors.DefaultSelector()
    processes=[]
    snapshots={}
    buffers={}
    invite=None
    logs=[]
    for role in ('host','guest'):
        proc=remote_launch(role) if remote_launch else None
        if proc is None:proc=launch_peer(binary,root/role,role,commands,audio,not external)
        processes.append(proc);selector.register(proc.stderr,selectors.EVENT_READ,role)
    def wait(condition,label,limit=35):
        nonlocal invite
        deadline=time.monotonic()+limit
        while time.monotonic()<deadline:
            for event,_ in selector.select(.1):
                chunk=os.read(event.fd,65536)
                if not chunk:
                    selector.unregister(event.fileobj)
                    continue
                role=event.data
                buffers[role]=buffers.get(role,b'')+chunk
                if len(buffers[role])>65536:raise AssertionError('Fixture output exceeded its bound')
                while b'\n' in buffers[role]:
                    raw,buffers[role]=buffers[role].split(b'\n',1)
                    line=raw.decode('utf-8',errors='replace')
                    if 'NEI_MULTI_INVITE ' in line:
                        invite=line.split('NEI_MULTI_INVITE ',1)[1].strip()
                    elif 'NEI_MULTI_STATE ' in line:
                        snapshots[role]=json.loads(line.split('NEI_MULTI_STATE ',1)[1])
                        snapshots[role]['received']=time.monotonic()
                    else:
                        logs.append(line.strip())
                        logs[:]=logs[-15:]
            if any(p.poll() is not None for p in processes):
                raise AssertionError(f'Native client exited during {label}: {logs}')
            if condition():
                outcome['checks'].append({'name':label,'milliseconds':round((time.monotonic()-(deadline-limit))*1000)})
                print(label+' passed',flush=True)
                return
        raise AssertionError(f'{label} timed out: {snapshots}; {logs}')
    sequence=0
    def command(host='',guest='',**extra):
        nonlocal sequence
        sequence+=1
        data=dict(sequence=sequence,host=host,guest=guest,**extra)
        for process in processes:
            if hasattr(process,'control'):process.control(data)
        temp=commands.with_suffix('.tmp');temp.write_text(json.dumps(data));temp.chmod(0o600);temp.replace(commands)
    def aligned(paused=False):
        if not all(r in snapshots for r in ('host','guest')):return False
        h,g=snapshots['host'],snapshots['guest']
        valid=h['active'] and g['active'] and h['paused']==g['paused']==paused and h['id']==g['id'] and abs(h['position']-g['position'])<.85
        if valid:outcome['maxVerifiedSkewSeconds']=max(outcome['maxVerifiedSkewSeconds'],abs(h['position']-g['position']))
        return valid
    try:
        wait(lambda:all(snapshots.get(r,{}).get('active') and snapshots[r]['position']>.4 for r in ('host','guest')),'Both embedded players opened synthetic audio')
        command(guest='personal-pause')
        wait(lambda:snapshots.get('guest',{}).get('paused') and abs(snapshots['guest']['position']-6)<.25,'Guest personal checkpoint prepared')
        command(host='host')
        wait(lambda:bool(invite) and snapshots.get('host',{}).get('role')=='host','Host room created')
        command(guest='hold')
        wait(lambda:snapshots.get('guest',{}).get('holding'),'An old playback transition is pending')
        joining=time.monotonic()
        command(guest='join',invitation=invite)
        wait(lambda:aligned() and snapshots['guest']['role']=='guest' and snapshots['guest']['connected'],'Two native players synchronized')
        if external:
            wait(lambda:snapshots["guest"].get("route")=="direct","Direct internet route verified",10)
            outcome["route"]="direct"
        assert time.monotonic()-joining<15,"joining must cancel an old transition before acquiring its gate"
        assert abs(snapshots['host']['volume']-73)<.1 and abs(snapshots['guest']['volume']-41)<.1
        command(host='disconnect')
        wait(lambda:snapshots.get('guest',{}).get('sequence')==sequence and not snapshots['guest']['connected'],'Connection loss pauses the listener')
        wait(lambda:aligned() and snapshots['guest']['connected'],'Automatic reconnection restores synchronization')
        command(host='pause')
        wait(lambda:aligned(True),'Host pause propagated')
        command(host='seek')
        wait(lambda:aligned(True) and abs(snapshots['guest']['position']-12)<.5,'Paused exact seek propagated')
        command(host='resume')
        wait(lambda:aligned() and snapshots['host']['position']>13,'Resume and elapsed position synchronized')
        if sample_sync:
            started=time.monotonic();samples=[];last=None
            def sampled():
                nonlocal last
                now=time.monotonic()
                if now-started>=2 and all(r in snapshots for r in ('host','guest')):
                    h,g=snapshots['host'],snapshots['guest']
                    marker=(h.get('received'),g.get('received'))
                    if marker!=last and h['active'] and g['active'] and not h['paused'] and not g['paused'] and not h.get('buffering') and not g.get('buffering') and h['id']==g['id']:
                        last=marker
                        samples.append(abs((h['position']+now-h['received'])-(g['position']+now-g['received'])))
                return now-started>=6
            wait(sampled,'Steady playback position samples collected',10)
            assert len(samples)>=10,'steady synchronization needs enough independent samples'
            ordered=sorted(samples)
            outcome['steadyPositionSkewSeconds']={'count':len(samples),'median':ordered[len(ordered)//2],
                'p95':ordered[min(len(ordered)-1,int(len(ordered)*.95))],'max':max(ordered)}
            assert outcome['steadyPositionSkewSeconds']['p95']<.6,'steady position skew exceeded fixture tolerance'
        command(host='track')
        wait(lambda:aligned() and snapshots['host']['id']=='aaaaaaaaaa2','Track change propagated')
        old=snapshots['guest']['generation']
        command(host='track')
        wait(lambda:aligned() and snapshots['guest']['generation']!=old,'Repeat of the same video uses a new playback generation')
        command(guest='attempt-control')
        wait(lambda:aligned() and snapshots['guest']['sequence']==sequence,'Guest controls cannot change the room')
        assert snapshots['host']['id']=='aaaaaaaaaa2'
        command(guest='ban')
        wait(lambda:snapshots['guest']['sequence']==sequence and (snapshots['guest']['paused'] or not snapshots['guest']['active']) and snapshots['host']['active'] and not snapshots['host']['paused'],'Guest artist ban silences only that listener')
        command(guest='unban')
        wait(lambda:aligned(),'Explicit resync after disabling the ban restores playback')
        if check_sleep:
            command(host='repeat',guest='sleep')
            wait(lambda:snapshots['guest']['suspended'] and snapshots['guest']['paused'],'Sleep timer suspends room playback',75)
            suspended=time.monotonic()
            wait(lambda:time.monotonic()-suspended>2 and snapshots['guest']['paused'] and snapshots['host']['active'],'Room synchronization respects the expired sleep timer')
            command(guest='resync')
            wait(lambda:aligned() and not snapshots['guest']['suspended'],'User resync explicitly resumes after the timer')
        command(host='leave')
        wait(lambda:snapshots['host']['role']=='idle' and snapshots['guest']['paused'] and not snapshots['guest']['connected'],'Host closes room and listener pauses')
        command(guest='leave')
        wait(lambda:snapshots['guest']['role']=='idle' and snapshots['guest']['id']=='aaaaaaaaaa3' and snapshots['guest']['paused'] and abs(snapshots['guest']['position']-6)<.3,'Personal queue and paused position restored')
        assert abs(snapshots['guest']['volume']-41)<.1
        outcome['passed']=True
        print('MultiListening native playback integration passed',flush=True)
    finally:
        try:command(host='quit',guest='quit')
        except (BrokenPipeError,OSError):pass
        for proc in processes:
            try:proc.wait(timeout=8)
            except subprocess.TimeoutExpired:
                import signal
                os.killpg(proc.pid,signal.SIGKILL);proc.wait()
        selector.close()
        outcome.setdefault('route',snapshots.get('guest',{}).get('route','unknown'))
        if report:
            report.parent.mkdir(parents=True,exist_ok=True)
            fd=os.open(report,os.O_WRONLY|os.O_CREAT|os.O_TRUNC,0o600)
            with os.fdopen(fd,'w') as stream:json.dump(outcome,stream,ensure_ascii=False,indent=2)

if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('binary',type=Path)
    parser.add_argument("--sleep",action="store_true",help="also wait for a real one-minute sleep timer")
    args=parser.parse_args()
    with tempfile.TemporaryDirectory(prefix='neisora-multi-playback-') as tmp:
        run(args.binary.resolve(strict=True),Path(tmp),args.sleep)
