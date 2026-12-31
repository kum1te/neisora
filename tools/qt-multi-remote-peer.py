"""Private SSH helper for a disposable headless Qt peer. Never log its stdout."""
import argparse
import importlib.util
import json
import math
import os
from pathlib import Path
import selectors
import signal
import struct
import tempfile
import wave

spec=importlib.util.spec_from_file_location('playback',Path(__file__).with_name('qt-multi-playback-check.py'))
base=importlib.util.module_from_spec(spec);spec.loader.exec_module(base)
COMMANDS=set('prepare personal-pause host join pause resume seek track attempt-control hold disconnect ban unban sleep repeat resync leave quit'.split())|{''}


def run(args):
    process=None
    def stop(signum,frame):raise KeyboardInterrupt
    signal.signal(signal.SIGTERM,stop);signal.signal(signal.SIGHUP,stop)
    with tempfile.TemporaryDirectory(prefix='neisora-remote-qt-') as name:
        root=Path(name);commands=root/'commands.json'
        commands.write_text('{"sequence":0,"host":"prepare","guest":"prepare"}');commands.chmod(0o600)
        audio=root/'tone.wav'
        with wave.open(str(audio),'wb') as stream:
            stream.setparams((1,2,24000,0,'NONE','not compressed'))
            stream.writeframes(b''.join(struct.pack('<h',int(700*math.sin(2*math.pi*440*i/24000))) for i in range(24000*30)))
        selector=selectors.DefaultSelector()
        try:
            process=base.launch_peer(args.binary,root/args.role,args.role,commands,audio,False)
            selector.register(0,selectors.EVENT_READ,'control')
            selector.register(process.stderr,selectors.EVENT_READ,'peer')
            control=b'';output=b''
            while process.poll() is None:
                for event,_ in selector.select(.2):
                    chunk=os.read(event.fd,65536)
                    if not chunk:return
                    if event.data=='control':
                        control+=chunk
                        if len(control)>16384:raise ValueError('control frame too large')
                        while b'\n' in control:
                            raw,control=control.split(b'\n',1);packet=json.loads(raw)
                            if not isinstance(packet,dict) or not set(packet)<=set('sequence host guest invitation'.split()):raise ValueError('invalid command schema')
                            if type(packet.get('sequence')) is not int or not 0<=packet['sequence']<10**9:raise ValueError('invalid command sequence')
                            if packet.get('host','') not in COMMANDS or packet.get('guest','') not in COMMANDS:raise ValueError('invalid command')
                            if 'invitation' in packet and (not isinstance(packet['invitation'],str) or len(packet['invitation'])>8192):raise ValueError('invalid invitation length')
                            pending=commands.with_suffix('.tmp');pending.write_text(json.dumps(packet));pending.chmod(0o600);pending.replace(commands)
                    else:
                        output+=chunk
                        if len(output)>65536:raise ValueError('peer frame too large')
                        while b'\n' in output:
                            raw,output=output.split(b'\n',1)
                            for marker in (b'NEI_MULTI_INVITE ',b'NEI_MULTI_STATE '):
                                if marker in raw:
                                    packet=raw[raw.index(marker):]
                                    os.write(1,packet+b'\n')
                                    break
            if process.returncode:raise SystemExit(process.returncode)
        finally:
            selector.close()
            if process is not None and process.poll() is None:
                os.killpg(process.pid,signal.SIGTERM)
                try:process.wait(timeout=5)
                except base.subprocess.TimeoutExpired:
                    os.killpg(process.pid,signal.SIGKILL);process.wait()


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary',type=Path,required=True)
    parser.add_argument('--role',choices=['host','guest'],required=True)
    args=parser.parse_args()
    try:run(args)
    except KeyboardInterrupt:pass
