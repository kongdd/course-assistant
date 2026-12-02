"""Kernel TUN and real TCP withdrawal; runs only in the disposable Debian QA guest."""
import contextlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
from uuid import uuid4

BIN = Path('/usr/local/lib/course-assistant')
NS = ('qa-issuer','qa-teacher','qa-student','qa-control')
NET = 'qa-tun-'+uuid4().hex
CORE = BIN/'easytier-core'
PY = sys.executable
FLAGS = ('--secure-mode','--private-mode','--disable-ipv6','--disable-upnp','--disable-p2p',
         '--stun-servers','--tcp-stun-servers','--disable-udp-hole-punching','--disable-tcp-hole-punching')


def run(*args, env=None, check=True):
    return subprocess.run(args,env=env,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,timeout=12,check=check)


def in_ns(ns,*args):
    return ('/usr/sbin/ip','netns','exec',ns,*args)


def wait(test):
    end=time.monotonic()+35
    while time.monotonic()<end:
        if test(): return
        time.sleep(.4)
    raise RuntimeError('fixture did not reach required state')


def check(probe):
    if os.geteuid()!=0 or Path('/sys/class/dmi/id/product_name').read_text().strip()!='Course QA disposable guest':
        raise RuntimeError('requires disposable QEMU guest')
    with tempfile.TemporaryDirectory(prefix='course-kernel-tun-') as tmp, contextlib.ExitStack() as stack:
        root=Path(tmp)
        def cleanup(*cmd): stack.callback(run,*cmd,check=False)
        run('ip','link','add','qatunbr','type','bridge'); cleanup('ip','link','del','qatunbr')
        run('ip','link','set','qatunbr','up')
        for n,ns in enumerate(NS,1):
            host=f'qap{n}'
            run('ip','netns','add',ns); cleanup('ip','netns','del',ns)
            run('ip','link','add',host,'type','veth','peer','name','mesh','netns',ns); cleanup('ip','link','del',host)
            run('ip','link','set',host,'master','qatunbr','up')
            run('ip','-n',ns,'link','set','lo','up'); run('ip','-n',ns,'link','set','mesh','up')
            run('ip','-n',ns,'addr','add',f'192.0.2.{n}/29','dev','mesh')
        def process(ns,*args,env=None,interactive=False):
            p=stack.enter_context(subprocess.Popen(in_ns(ns,*args),env=env,stdin=subprocess.PIPE if interactive else subprocess.DEVNULL,
                stdout=subprocess.PIPE if interactive else subprocess.DEVNULL,stderr=subprocess.DEVNULL,text=interactive))
            def stop():
                if p.poll() is None:
                    p.terminate()
                    try: p.wait(timeout=5)
                    except subprocess.TimeoutExpired: p.kill()
            stack.callback(stop)
            return p,stop
        def rpc(*args):
            return json.loads(run(*in_ns(NS[0],BIN/'easytier-cli','-p','127.0.0.1:18121','-o','json',*args),env={}).stdout)
        def ready():
            try: return rpc('node','info')['ipv4_addr']=='10.144.77.2/24'
            except subprocess.CalledProcessError: return False
        keys=root/'keys'
        peer='tcp://192.0.2.1:18122'
        process(NS[0],CORE,*FLAGS,'--hostname','course-issuer','--no-tun','-i','10.144.77.2/24','-l',peer,
            '--state-dir',root/NS[0],'--credential-file',keys,'-r','127.0.0.1:18121',
            env={'ET_NETWORK_NAME':NET,'ET_NETWORK_SECRET':uuid4().hex+uuid4().hex})
        wait(ready)
        def member(ns,octet):
            grant=rpc('credential','generate','--ttl','300','--reusable','false')
            policy=probe.parent/('teacher-resource.toml' if octet==1 else 'student-ingress.toml')
            proc,stop=process(ns,CORE,*FLAGS,'-c',policy,'--dev-name','qatun','--no-listener','-i',f'10.144.77.{octet}/24',
                '-p',peer,'--state-dir',root/ns,env={'ET_NETWORK_NAME':NET,'ET_CREDENTIAL':grant['credential_secret']})
            return grant,proc,stop
        _,teacher,_=member(NS[1],1)
        grant,student,stop_student=member(NS[2],3)
        _,control,_=member(NS[3],4)
        def route(ns, target, source):
            try:
                route,=json.loads(run('ip','-n',ns,'-j','route','get',target).stdout)
                link,=json.loads(run('ip','-n',ns,'-d','-j','link','show','dev','qatun').stdout)
                return route['dev']=='qatun' and route['prefsrc']==source and link['linkinfo']['info_kind']=='tun'
            except (subprocess.CalledProcessError,KeyError,ValueError): return False
        wait(lambda:route(NS[1],'10.144.77.3','10.144.77.1') and route(NS[2],'10.144.77.1','10.144.77.3')
             and route(NS[3],'10.144.77.1','10.144.77.4'))
        assert teacher.poll() is student.poll() is control.poll() is None
        process(NS[1],PY,probe,'serve')
        def read(ns,ip):
            return run(*in_ns(ns,PY,probe,'read','--source',ip),check=False).returncode
        wait(lambda:read(NS[2],'10.144.77.3')==0 and read(NS[3],'10.144.77.4')==0)
        witness,_=process(NS[2],PY,probe,'observe','--source','10.144.77.3',interactive=True)
        assert witness.stdout.readline().startswith('Existing and fresh requests verified.')
        assert rpc('credential','revoke',grant['credential_id']).get('success') is True
        out,_=witness.communicate('\n',timeout=40)
        evidence=json.loads(out); assert witness.returncode==0 and evidence['existing']==evidence['fresh']=='no_reply'
        assert read(NS[3],'10.144.77.4')==0 and read(NS[2],'10.144.77.3')==1
        stop_student()
        wait(lambda:run('ip','-n',NS[2],'link','show','qatun',check=False).returncode!=0)
        assert read(NS[3],'10.144.77.4')==0


if __name__=='__main__':
    try:
        if not __debug__: raise RuntimeError('assertions required')
        check(Path(sys.argv[1]).resolve())
    except Exception as exc:
        import traceback
        lines=[f.lineno for f in traceback.extract_tb(exc.__traceback__) if Path(f.filename)==Path(__file__)]
        print('COURSE-QA-FAIL kernel tun',type(exc).__name__,*(str(n) for n in lines),flush=True)
        sys.exit(1)
    print('COURSE-QA-KERNEL-TUN',flush=True)
