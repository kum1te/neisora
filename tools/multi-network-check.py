"""Exercise the real MultiListening transport locally or against a disposable SSH host.

Build network-peer with neisora-multilistening/test-utils. Peer stdout is private
control IPC containing temporary invitations; it must never be copied into logs.
Only allowlisted state and the transport's typed diagnostics enter the report.
Firewall tests affect only the explicitly selected disposable remote test UID.
"""
import argparse
import json
import math
import os
from pathlib import Path
import re
import selectors
import shlex
import signal
import subprocess
import time
import uuid

STAGES=set('host_requested join_requested command_rejected settings invitation bind relay relay_ready invite_ready accept connect frame stream hello welcome first_state route retry synchronize worker local_queue local_stop restore suspend leave closed'.split())
OUTCOMES=set('started ready failed waiting cancelled changed'.split())
FAULTS=set('timeout dns tls tls_expired tls_untrusted permission refused no_route address_in_use no_address self_connect frame_size io connection closed relay_auth relay_protocol no_relay invite_prefix invite_size invite_encoding invite_schema invite_version invite_token invite_address version authentication room_full removed protocol worker_stopped invalid_command invalid_settings cancelled unknown'.split())
DETAILS=set('causes fault osCode attempt limit durationMs relayCount connectedRelays directAddresses relaySlot direct value'.split())


def safe_trace(events):
    if not isinstance(events,list) or len(events)>768: raise ValueError('invalid trace list')
    for event in events:
        if not isinstance(event,dict) or set(event)!=set('sequence session timestampMs elapsedMs stage outcome detail'.split()): raise ValueError('invalid trace schema')
        if event['stage'] not in STAGES or event['outcome'] not in OUTCOMES: raise ValueError('invalid trace category')
        for key in ('sequence','session','timestampMs','elapsedMs'):
            if type(event[key]) is not int or not 0<=event[key]<2**64: raise ValueError('invalid trace counter')
        detail=event['detail']
        if not isinstance(detail,dict) or not set(detail)<=DETAILS: raise ValueError('invalid trace detail')
        for key,value in detail.items():
            if key=='fault':
                if value not in FAULTS: raise ValueError('invalid fault')
            elif key=='causes':
                if not isinstance(value,list) or len(value)>16 or any(v not in FAULTS for v in value): raise ValueError('invalid causes')
            elif key=='direct':
                if type(value) is not bool: raise ValueError('invalid route flag')
            elif type(value) is not int or not (-2**31 if key=='osCode' else 0)<=value<2**64:
                raise ValueError('invalid trace value')
    return events


class Peer:
    def __init__(self, command, selector):
        self.process = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                        stderr=subprocess.DEVNULL, start_new_session=True)
        self.buffer = b''
        self.latest = {}
        self.invitation = None
        self.invite_revision = 0
        self.diagnostics = None
        self.diagnostic_revision = 0
        self.error = None
        self.states = []
        selector.register(self.process.stdout, selectors.EVENT_READ, self)

    def send(self, command, **fields):
        packet = json.dumps(dict(command=command, **fields), separators=(',', ':')).encode()+b'\n'
        if len(packet)>16384:
            raise RuntimeError('control request too large')
        self.process.stdin.write(packet)
        self.process.stdin.flush()

    def receive(self):
        chunk = os.read(self.process.stdout.fileno(), 65536)
        if not chunk:
            raise RuntimeError('test peer exited')
        self.buffer += chunk
        if len(self.buffer)>2*1024*1024:
            raise RuntimeError('peer response too large')
        while b'\n' in self.buffer:
            raw, self.buffer = self.buffer.split(b'\n',1)
            packet = json.loads(raw)
            event = packet.get('event')
            if event == 'invitation':
                self.invitation = packet['invitation']
                self.invite_revision += 1
            elif event == 'diagnostics':
                self.diagnostics = safe_trace(packet['events'])
                self.diagnostic_revision += 1
            elif event == 'error':
                code=packet.get('code')
                self.error = code if code in ('host','join','invitation','wrong_state','invalid_control') else 'peer_error'
            else:
                self.latest[event] = packet
                if event == 'state':
                    state = {k:packet.get(k) for k in ('connected','reconnecting','direct','latencyMs','queueCount','attempt','phase')}
                    snapshot = packet.get('snapshot') or {}
                    state.update({k:snapshot.get(k) for k in ('sequence','generation','position','paused')})
                    for key,value in state.items():
                        if value is None:continue
                        if key=='phase':
                            if value not in STAGES:raise ValueError('invalid state phase')
                        elif key in ('connected','reconnecting','direct','paused'):
                            if type(value) is not bool:raise ValueError('invalid state flag')
                        elif type(value) not in (int,float) or not math.isfinite(value) or not 0<=value<2**64:
                            raise ValueError('invalid state value')
                    self.states.append(state)
                    self.states = self.states[-128:]

    def close(self):
        try:
            self.send('quit')
            self.process.stdin.close()
            self.process.wait(timeout=6)
        except (BrokenPipeError, OSError, subprocess.TimeoutExpired):
            if self.process.poll() is None:
                os.killpg(self.process.pid, signal.SIGKILL)
                self.process.wait()
        self.invitation = None


def ssh_command(args):
    if not re.fullmatch(r'[A-Za-z0-9_@.\-:\[\]]+', args.remote) or args.remote.startswith('-'):
        raise ValueError('invalid SSH destination')
    command = ['ssh','-T','-o','BatchMode=yes','-o','ConnectTimeout=15',
               '-o','ServerAliveInterval=15','-o','ServerAliveCountMax=2']
    if args.identity:
        command += ['-i', str(args.identity), '-o', 'IdentitiesOnly=yes']
    if args.known_hosts:
        command += ['-F','/dev/null','-o','StrictHostKeyChecking=yes',
                    '-o','UserKnownHostsFile='+str(args.known_hosts)]
    if getattr(args,'ssh_control',None):command+=['-S',str(args.ssh_control)]
    return command+[args.remote]


def main(args):
    selector = selectors.DefaultSelector()
    peers = []
    report = {'schema':1,'checks':[],'passed':False,'remote':bool(args.remote),
              'relaysAllowed':args.allow_relays,'hostSide':args.host_side}
    firewall_active = False
    table = 'neisora_probe_'+uuid.uuid4().hex[:12]
    ssh = ssh_command(args) if args.remote else None

    def remote_run(command, data=None):
        for attempt in range(3):
            input_options={'input':data} if data is not None else {'stdin':subprocess.DEVNULL}
            result=subprocess.run(ssh+[shlex.join(command)],**input_options,stdout=subprocess.PIPE,
                                  stderr=subprocess.PIPE,timeout=30)
            if result.returncode!=255:break
            time.sleep(.5)
        if result.returncode:
            text=result.stderr.lower()
            reason=next((label for needle,label in [(b'file exists','exists'),(b'syntax error','syntax'),
                (b'permission denied','permission'),(b'connection refused','refused'),
                (b'connection reset','reset'),(b'timed out','timeout'),(b'no route','no_route')]
                if needle in text),'unknown')
            raise RuntimeError(f'remote_{command[0]}_exit_{result.returncode}_{reason}')
        return result.stdout

    def firewall(enable):
        nonlocal firewall_active
        if enable:
            uid=int(remote_run(['id','-u',args.remote_run_as]).strip())
            if uid==0:
                raise RuntimeError('firewall tests require a dedicated non-root remote test user')
            rules=f'table inet {table} {{\n chain output {{\n type filter hook output priority -1; policy accept;\n meta skuid {uid} udp dport != 53 counter drop;\n }}\n}}\n'
            firewall_active = True
            remote_run(['nft','-f','-'],rules.encode())
        else:
            counters=json.loads(remote_run(['nft','-j','list','table','inet',table]))
            packets=sum(expression['counter']['packets'] for item in counters['nftables'] for expression in item.get('rule',{}).get('expr',[]) if 'counter' in expression)
            report.setdefault('faults',[]).append({'droppedPackets':packets})
            remote_run(['nft','delete','table','inet',table])
            firewall_active = False

    def wait(predicate, label, timeout=50):
        start=time.monotonic()
        while time.monotonic()-start<timeout:
            for event,_ in selector.select(.1):
                event.data.receive()
            if any(peer.error for peer in peers):
                raise RuntimeError('peer rejected control: '+','.join(p.error for p in peers if p.error))
            if predicate():
                report['checks'].append({'name':label,'milliseconds':round((time.monotonic()-start)*1000)})
                print('PASS:',label,flush=True)
                return
        raise RuntimeError('timed out: '+label)

    def diagnostics(peer):
        revision=peer.diagnostic_revision
        peer.send('diagnostics')
        wait(lambda:peer.diagnostic_revision>revision,'typed diagnostics received',5)
        return peer.diagnostics

    try:
        if args.block_remote_udp:
            firewall(True)
        local=Peer([str(args.binary.resolve())],selector);peers.append(local)
        if args.remote:
            command=['timeout','240',args.remote_binary]
            if args.remote_run_as:
                command=['setpriv','--reuid='+args.remote_run_as,'--regid='+args.remote_run_as,'--init-groups']+command
            other=Peer(ssh+[shlex.join(command)],selector)
        else:
            other=Peer([str(args.binary.resolve())],selector)
        peers.append(other)
        wait(lambda:all('ready' in p.latest for p in peers),'both native transport peers started',20)
        host,guest=(other,local) if args.host_side=='remote' else (local,other)
        host.send('host',allow_relays=args.allow_relays)
        wait(lambda:host.invitation is not None,'host invitation ready')
        if args.allow_relays:
            deadline=time.monotonic()+25
            while True:
                events=diagnostics(host)
                if any(e['stage']=='relay' and e['outcome']=='ready' for e in events): break
                if time.monotonic()>deadline: raise RuntimeError('optional host relay unavailable')
                time.sleep(.5)
            revision=host.invite_revision
            host.send('invitation')
            wait(lambda:host.invite_revision>revision,'fresh invitation includes current route',5)
        guest.send('join',invitation=host.invitation,allow_relays=args.allow_relays)
        wait(lambda:'joining' in guest.latest,'guest accepted invitation')
        if args.expect_unreachable:
            wait(lambda:bool(guest.latest.get('state',{}).get('error')),'unreachable route reports bounded failure')
            if any(s.get('connected') for s in guest.states): raise RuntimeError('unexpected connection')
        else:
            wait(lambda:guest.latest.get('state',{}).get('connected') and guest.latest.get('state',{}).get('snapshot') is not None,'real network handshake completed')
            direct=guest.latest['state']['direct']
            if args.expect_route!='either' and direct!=(args.expect_route=='direct'):
                raise RuntimeError('unexpected transport route')
            report['route']='direct' if direct else 'relay'
            if args.outage:
                firewall(True)
                wait(lambda:not guest.latest.get('state',{}).get('connected',True),'packet loss detected',35)
                firewall(False)
                wait(lambda:guest.latest.get('state',{}).get('connected') and guest.latest.get('state',{}).get('snapshot') is not None,'network recovered automatically',50)
            for reset in range(3):
                host.send('disconnect')
                wait(lambda:not guest.latest.get('state',{}).get('connected',True),f'connection reset {reset+1} detected',15)
                wait(lambda:guest.latest.get('state',{}).get('connected') and guest.latest.get('state',{}).get('snapshot') is not None,f'connection reset {reset+1} recovered',40)
            for sequence,generation,paused,position in [(2,1,True,12),(3,1,False,20),(4,2,True,5),(5,3,True,7)]:
                snapshot={'sequence':sequence,'generation':generation,'track':{'id':'aaaaaaaaaa2' if generation>1 else 'aaaaaaaaaa1',
                          'title':'Synthetic fixture','artist':'Fixture','duration':120},'position':position,
                          'paused':paused,'buffering':False,'active':True}
                host.send('publish',snapshot=snapshot)
                def received_state():
                    received=guest.latest.get('state',{}).get('snapshot') or {}
                    return received.get('generation')==generation and received.get('paused')==paused and abs(received.get('position',-100)-position)<1
                wait(received_state,f'state {sequence} propagated',15)
                received=guest.latest['state']['snapshot']
                assert received['generation']==generation and received['paused']==paused
                assert abs(received['position']-position)<1
            host.send('queue',revision=1,tracks=[snapshot['track'],snapshot['track']])
            wait(lambda:guest.latest.get('state',{}).get('queueCount')==2,'queue propagated',10)
            host.send('leave')
            wait(lambda:not guest.latest.get('state',{}).get('connected',True),'host close propagated',15)
        report['diagnostics']=[diagnostics(peer) for peer in peers]
        if not args.allow_relays:
            assert not any(e['stage'] in ('relay','relay_ready') for events in report['diagnostics'] for e in events)
            report['checks'].append({'name':'no relay stages without permission'})
        report['states']=[peer.states for peer in peers]
        report['passed']=True
    except Exception as error:
        report['failure']=str(error) if isinstance(error,(RuntimeError,AssertionError)) else type(error).__name__
        for peer in peers:
            try:diagnostics(peer)
            except Exception:pass
        report['diagnostics']=[peer.diagnostics or [] for peer in peers]
        report['states']=[peer.states for peer in peers]
        print('FAIL:',report['failure'],flush=True)
    finally:
        for peer in peers:peer.close()
        selector.close()
        if firewall_active:
            try:firewall(False)
            except Exception as error:
                report['passed']=False
                report['cleanupFailure']=type(error).__name__
        if args.report:
            args.report.parent.mkdir(parents=True,exist_ok=True)
            fd=os.open(args.report,os.O_WRONLY|os.O_CREAT|os.O_TRUNC,0o600)
            with os.fdopen(fd,'w') as stream:json.dump(report,stream,ensure_ascii=False,indent=2)
    return 0 if report['passed'] else 1


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('binary',type=Path)
    parser.add_argument('--remote',help='SSH destination of a disposable test server')
    parser.add_argument('--remote-binary',default='/var/tmp/neisora-network-check/network-peer')
    parser.add_argument('--remote-run-as',default='neisora-test')
    parser.add_argument('--identity',type=Path)
    parser.add_argument('--known-hosts',type=Path)
    parser.add_argument('--ssh-control',type=Path)
    parser.add_argument('--host-side',choices=['remote','local'],default='remote')
    parser.add_argument('--allow-relays',action='store_true')
    parser.add_argument('--block-remote-udp',action='store_true')
    parser.add_argument('--outage',action='store_true')
    parser.add_argument('--expect-route',choices=['direct','relay','either'],default='direct')
    parser.add_argument('--expect-unreachable',action='store_true')
    parser.add_argument('--report',type=Path)
    args=parser.parse_args()
    if (args.block_remote_udp or args.outage) and not args.remote:parser.error('packet-loss checks require a disposable remote test host')
    raise SystemExit(main(args))
