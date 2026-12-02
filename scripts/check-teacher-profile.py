"""Test the delivered profile as the teacher node's only identity, address and access policy."""
from contextlib import ExitStack, contextmanager
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
import threading
import time
import tomllib

et = runpy.run_path(str(Path(__file__).with_name('check-credentials.py')))
root = Path(__file__).resolve().parents[1]
script = next(p for p in (root/'deploy/teacher-profile.py',root/'teacher-profile.py') if p.is_file())


def check():
    with tempfile.TemporaryDirectory(prefix='teacher-profile-') as tmp, ExitStack() as stack:
        base = Path(tmp); out = base/'teacher.toml'
        ir, il, tr, sr, forward, denied, other_rpc, other_help, other_web, teacher_help, sl = et['local_ports'](11)
        peer=f'tcp://127.0.0.1:{il}'
        student_peer=f'tcp://127.0.0.1:{sl}'
        def help_forward(port): return f'tcp://127.0.0.1:{port}/10.144.77.3:21118'
        def service(port, marker):
            http=stack.enter_context(et['ThreadingHTTPServer'](('127.0.0.1',port),et['Resource'])); http.marker=marker
            threading.Thread(target=http.serve_forever,daemon=True).start(); stack.callback(http.shutdown)
            return http.server_port
        public=service(18080,b'course'); private=service(0,b'private')
        service(21118,b'consent-port-fixture')  # Only a loopback HTTP fixture, never RustDesk.
        for role in ('issuer','teacher','student','other'): (base/role).mkdir()
        stack.enter_context(et['node'](base/'issuer','course-issuer','10.144.77.2/24',ir,{'ET_NETWORK_SECRET':et['SECRET']},
            ['--bind-device','false','-l',peer,'--credential-file',str(base/'keys')]))
        def invoke(*args, ok=True, rpc=ir):
            p=subprocess.run([sys.executable,script,'--cli',et['CLI'],'--rpc-port',str(rpc),*args],capture_output=True,timeout=12)
            assert (p.returncode==0)==ok and et['SECRET'].encode() not in p.stdout+p.stderr
            return p.stdout+p.stderr
        def grants(): return et['cli'](ir,'credential','list').get('credentials',[])
        shared=base/'shared'; shared.mkdir(); shared.chmod(0o755)
        invoke('issue',peer,shared/'unsafe.toml',ok=False); assert not grants()
        log=invoke('issue',peer,out); original=out.read_bytes(); conf=tomllib.loads(original.decode())
        secret=conf['secure_mode']['local_private_key'].encode()
        assert out.stat().st_mode & 0o777==0o600 and secret not in log and et['SECRET'].encode() not in original
        invoke('issue',peer,out,ok=False); assert out.read_bytes()==original
        invoke('issue',peer,base/'retry.toml'); assert (base/'retry.toml').read_bytes()==original and len(grants())==1
        record=grants()[0]
        assert record['reusable'] is False and 7100 < int(record['expiry_unix'])-time.time() <= 7200
        @contextmanager
        def teacher(path,direct=False):
            cmd=[et['CORE'],'-c',path,'--no-tun','--bind-device','false','--disable-p2p','--stun-servers','--tcp-stun-servers',
                 '--disable-udp-hole-punching','--disable-tcp-hole-punching','-r',f'127.0.0.1:{tr}']
            if direct: cmd+=['-p',student_peer]
            cmd+=['--port-forward',help_forward(teacher_help)]
            with subprocess.Popen(cmd,cwd=base/'teacher',env=et['ENV'],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL) as p:
                try:
                    def ready():
                        if p.poll() is not None: raise RuntimeError('teacher core exited')
                        try: info=et['cli'](tr,'node','info')
                        except RuntimeError: return False
                        assert all(not s.startswith(('tcp:','udp:')) for s in info.get('listeners',[]))
                        return info['hostname']=='course-teacher' and info['ipv4_addr']=='10.144.77.1/24'
                    et['until'](ready,'running teacher profile and local RPC',10)
                    yield
                finally:
                    if p.poll() is None: p.terminate()
                    try: p.wait(4)
                    except subprocess.TimeoutExpired: p.kill()
        student=et['cli'](ir,'credential','generate','--ttl','300','--reusable','false')
        stack.enter_context(et['node'](base/'student','student','10.144.77.3/24',sr,{'ET_CREDENTIAL':student['credential_secret']},
            ['-c',str(script.with_name('student-ingress.toml')),'-l',student_peer,'--bind-device','false','-p',peer,'--port-forward',f'tcp://127.0.0.1:{forward}/10.144.77.1:{public}',f'tcp://127.0.0.1:{denied}/10.144.77.1:{private}']))
        other=et['cli'](ir,'credential','generate','--ttl','300','--reusable','false')
        stack.enter_context(et['node'](base/'other','other','10.144.77.4/24',other_rpc,{'ET_CREDENTIAL':other['credential_secret']},
            ['--no-listener','--bind-device','false','-p',peer,student_peer,'--port-forward',help_forward(other_help),f'tcp://127.0.0.1:{other_web}/10.144.77.1:{public}']))
        def help_ok(port): return et['fetch'](port,b'consent-port-fixture')
        def refused(port):
            def drops(): return int(et['cli'](sr,'acl','stats')['global'].get('InboundPacketsDropped',0))
            before=drops(); assert not help_ok(port)
            et['until'](lambda:drops()>before,'inbound drop observed on student receiver',5)
        def path_to_student(rpc): return next((p['cost'] for p in et['cli'](rpc,'peer') if p['ipv4']=='10.144.77.3'),None)
        def visible(): return any(p['hostname']=='course-teacher' and p['ipv4']=='10.144.77.1' for p in et['cli'](ir,'peer'))
        def served(): return visible() and et['fetch'](forward,b'course')
        with teacher(out):
            et['until'](served,'generated teacher profile reached by student')
            assert et['fetch'](private,b'private') and not et['fetch'](denied,b'private')
            et['until'](lambda:help_ok(teacher_help) and et['fetch'](other_web,b'course'),'teacher group access and second student health')
            assert path_to_student(tr)=='relay(2)' and path_to_student(other_rpc)=='p2p'
            refused(other_help); assert help_ok(teacher_help)
            invoke('revoke',rpc=tr,ok=False); assert served()
            invoke('revoke'); invoke('revoke'); et['until'](lambda:not visible() and not et['fetch'](forward,b'course'),'teacher withdrawal')
        with teacher(out):
            for _ in range(8):
                assert not visible() and not et['fetch'](forward,b'course'); time.sleep(.5)
        assert {g['credential_id'] for g in grants()}=={student['credential_id'],other['credential_id']}
        # Previous teacher profiles had exactly the same .1 address but no issuer-granted role.
        legacy=et['cli'](ir,'credential','generate','--ttl','300','--reusable','false')
        old_profile=base/'legacy.toml'; old_profile.write_bytes(original.replace(secret,legacy['credential_secret'].encode()))
        with teacher(old_profile):
            et['until'](served,'legacy teacher at .1 before role migration'); refused(teacher_help)
        et['cli'](ir,'credential','revoke',legacy['credential_id'])
        new=base/'replacement.toml'; invoke('issue',peer,new); assert tomllib.loads(new.read_text())['secure_mode']['local_private_key'].encode()!=secret
        with teacher(new,direct=True):
            et['until'](lambda:path_to_student(tr)=='p2p' and served() and help_ok(teacher_help),'fresh teacher via direct path')
            refused(other_help)
        print('PASS: student receiver allows teacher role at .1 on TCP 21118; drops ordinary peer and pre-role .1; course HTTP remains accessible')
        invoke('revoke')
        et['cli'](ir,'credential','generate','--credential-id',record['credential_id'],'--ttl','300','--reusable','true')
        unsafe=base/'wrong-policy.toml'; invoke('issue',peer,unsafe,ok=False); assert not unsafe.exists()
        invoke('revoke')
        print('PASS: private teacher profile, same grant on retry, actual .1 and resource ACL, old profile denied after revoke, other student retained, replacement works')


if __name__=='__main__':
    if not __debug__: sys.exit('assertions required')
    check()
