"""Two real Qt/libmpv players across SSH-controlled machines, with private profiles.

Only run the remote fixture on a disposable test server, using the Linux runtime
matching the fixture build. SSH transports control, not the room connection.
Room traffic goes directly between the two native clients over normal networking.
"""
import argparse
import importlib.util
import json
from pathlib import Path
import shlex
import subprocess
import tempfile


def module(name,filename):
    spec=importlib.util.spec_from_file_location(name,Path(__file__).with_name(filename))
    value=importlib.util.module_from_spec(spec);spec.loader.exec_module(value);return value


playback=module('playback','qt-multi-playback-check.py')
transport=module('transport','multi-network-check.py')


class RemoteProcess:
    def __init__(self,args,role):
        command=['timeout','240','python3',args.remote_helper,'--binary',args.remote_binary,'--role',role]
        if args.remote_run_as:
            command=['setpriv','--reuid='+args.remote_run_as,'--regid='+args.remote_run_as,'--init-groups']+command
        self.process=subprocess.Popen(transport.ssh_command(args)+[shlex.join(command)],
                                      stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,start_new_session=True,text=True)
        self.stderr=self.process.stdout
        self.pid=self.process.pid

    def control(self,data):
        raw=json.dumps(data)+'\n'
        if len(raw.encode())>16384:raise ValueError('control frame too large')
        self.process.stdin.write(raw);self.process.stdin.flush()

    def poll(self):return self.process.poll()
    def wait(self,timeout=None):return self.process.wait(timeout=timeout)


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('binary',type=Path)
    parser.add_argument('--remote',required=True)
    parser.add_argument('--remote-binary',default='/var/tmp/neisora-network-check/AppDir/neisora-qt')
    parser.add_argument('--remote-helper',default='/var/tmp/neisora-network-check/tools/qt-multi-remote-peer.py')
    parser.add_argument('--remote-run-as',default='neisora-test')
    parser.add_argument('--remote-role',choices=['host','guest'],default='host')
    parser.add_argument('--identity',type=Path)
    parser.add_argument('--known-hosts',type=Path)
    parser.add_argument('--ssh-control',type=Path)
    parser.add_argument('--report',type=Path)
    args=parser.parse_args()
    with tempfile.TemporaryDirectory(prefix='neisora-multi-internet-') as root:
        playback.run(args.binary.resolve(strict=True),Path(root),remote_launch=lambda role:RemoteProcess(args,role) if role==args.remote_role else None,
                     external=True,report=args.report,sample_sync=True)
