"""Authorized two-host no-TUN acceptance: SSH loopback transport, HTTPS, and real mesh withdrawal."""
import argparse
from contextlib import ExitStack, closing, contextmanager
import hashlib
from http.client import HTTPSConnection
import json
import os
from pathlib import Path
import re
import runpy
import secrets
import select
import shutil
import ssl
import subprocess
import sys
import tarfile
import tempfile
import threading
import time
import traceback
import uuid
import zipfile

HERE = Path(__file__).resolve().parent
ET = runpy.run_path(str(HERE/'check-credentials.py'))
FIELD = runpy.run_path(str(HERE/'check-withdrawal-path.py'))


@contextmanager
def process(cmd, **kwargs):
    with subprocess.Popen(cmd, **kwargs) as p:
        try:
            yield p
        finally:
            if p.poll() is None:
                p.terminate()
                try:
                    p.wait(3)
                except subprocess.TimeoutExpired:
                    p.kill()


def guest():
    root = HERE
    assert os.geteuid() != 0 and re.fullmatch(r'/tmp/course-ssh\.[A-Za-z0-9]+', str(root))
    cfg = json.loads((root/'fixture.json').read_text())
    rpc, mesh, teacher_rpc, backend, tls = ET['local_ports'](5)
    peer = f'tcp://127.0.0.1:{mesh}'
    iid, network = str(uuid.uuid4()), 'course-ssh-'+uuid.uuid4().hex
    core, cli = root/'easytier-core', root/'easytier-cli'
    ET['ENV'].update(HOME=str(root), XDG_DATA_HOME=str(root), XDG_CONFIG_HOME=str(root), XDG_CACHE_HOME=str(root))
    env = {k:v for k,v in ET['ENV'].items() if not k.startswith('COURSE_')}
    opts = dict(env=env, cwd=root, stdin=subprocess.DEVNULL,
                stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    with ExitStack() as stack:
        web = stack.enter_context(ET['ThreadingHTTPServer'](('127.0.0.1', 0), FIELD['Resource']))
        threading.Thread(target=web.serve_forever, daemon=True).start()
        issuer = root/'issuer'; issuer.mkdir()
        teacher = root/'teacher'; teacher.mkdir(mode=0o700)
        pin = issuer/'id.toml'; pin.write_text(f'instance_id = "{iid}"\n')
        stack.enter_context(ET['node'](issuer, 'course-issuer', '10.144.77.2/24', rpc,
            {'ET_NETWORK_SECRET':secrets.token_hex(32)}, ['--config-file', str(pin), '--instance-name', network,
                '--bind-device','false','-l',peer,'--credential-file',str(issuer/'keys')],
            core=core, client=cli, network=network))
        # Only the fixture copy changes: keep the published teacher ACL but use a free test port.
        acl = root/'teacher-resource.toml'
        assert '18080' in acl.read_text()
        acl.write_text(acl.read_text().replace('18080', str(web.server_port)))
        profile = teacher/'profile.toml'
        subprocess.run([sys.executable, root/'teacher-profile.py','--cli',cli,'--rpc-port',str(rpc),
            '--instance-id',iid,'issue',peer,profile], **opts, timeout=15, check=True)
        stack.enter_context(process([core,'-c',profile,'--no-tun','--bind-device','false','--disable-p2p',
            '--stun-servers','--tcp-stun-servers','--disable-udp-hole-punching','--disable-tcp-hole-punching',
            '--state-dir',teacher,'-r',f'127.0.0.1:{teacher_rpc}'], **opts))
        backend_addr = f'127.0.0.1:{backend}'
        course = dict(env, COURSE_NAME='ssh-qa', COURSE_TEACHER_TOKEN=cfg['admin'],
            COURSE_WEB_LISTEN=backend_addr, COURSE_WEB_DB=str(root/'classroom.db'),
            COURSE_CLASSROOM_URL=f'https://localhost:{cfg["tls"]}', COURSE_WEB_HOST=f'localhost:{cfg["tls"]}',
            COURSE_ADMIN_RPC=f'127.0.0.1:{rpc}', COURSE_EASYTIER_CLI=str(cli), COURSE_ISSUER_INSTANCE_ID=iid,
            ET_NETWORK_NAME=network, COURSE_PEER=f'tcp://127.0.0.1:{cfg["mesh"]}')
        stack.enter_context(process([root/'classroom'], **dict(opts, env=course)))
        caddy = root/'Caddyfile'
        caddy.write_text('{\n admin off\n auto_https off\n skip_install_trust\n}\n'+
            (root/'Caddyfile.managed.example').read_text().replace('127.0.0.1:18119', backend_addr)
            .replace('classroom.example.com {', f'https://localhost:{tls} {{\n bind 127.0.0.1\n tls leaf.pem leaf.key'))
        stack.enter_context(process([root/'caddy','run','--adapter','caddyfile','--config',caddy], **opts))
        def listening():
            try:
                with socket_https(tls, root/'ca.pem') as conn:
                    conn.request('GET','/api/course', headers={'Host':f'localhost:{cfg["tls"]}'})
                    return conn.getresponse().status == 200
            except OSError:
                return False
        ET['until'](listening,'remote packaged classroom through Caddy')
        print(json.dumps([mesh,tls,web.server_port]),flush=True)
        sys.stdin.buffer.read(1)  # EOF on lost SSH session also tears down all child processes.


def socket_https(port, ca):
    return closing(HTTPSConnection('localhost',port,context=ssl.create_default_context(cafile=ca),timeout=3))


def stage(root, linux, caddy):
    def verified(path, expected):
        with path.open('rb') as f:
            if hashlib.file_digest(f,'sha256').hexdigest() != expected:
                raise ValueError(f'Unrecognized QA artifact: {path.name}')
    verified(linux,'8dc4f8576c7a4978c1f000630014b75ec88d172f6cb10935e72092ddd5ec7a9a')
    verified(caddy,'5b8cb7faf8726a2028ad96a66e54e6e81e8f361bc6175e5d22bbd997cc5177fb')
    release = HERE.parent/'dist/linux-x64-test.tar.gz'
    verified(release,release.with_name(release.name+'.sha256').read_text().split()[0])
    with tarfile.open(release) as arc:
        for name in ('classroom','teacher-profile.py','teacher-resource.toml','Caddyfile.managed.example',
                     'scripts/check-withdrawal-path.py','scripts/check-classroom-origin.py','scripts/check-credentials.py'):
            (root/Path(name).name).write_bytes(arc.extractfile('linux-x64/'+name).read())
    with zipfile.ZipFile(linux) as arc:
        for name in ('easytier-core','easytier-cli'):
            (root/name).write_bytes(arc.read('easytier-linux-x86_64/'+name))
    with tarfile.open(caddy) as arc:
        member = next(m for m in arc if m.isfile() and m.name.lstrip('./')=='caddy')
        (root/'caddy').write_bytes(arc.extractfile(member).read())
    for name in ('classroom','caddy','easytier-core','easytier-cli'):
        (root/name).chmod(0o700)
    shutil.copyfile(__file__, root/'check-ssh-mesh.py')


def verify(call, root, ports, remote_resource, partition=None):
    mesh, tls, ar, af, br, bf, cr, cf, *extra = ports
    def enroll(student_no):
        receipt = call('apply',{'course':'ssh-qa','name':'Fixture','class_name':'QA','student_no':str(student_no)},status=201)['receipt']
        call('review',{'ids':[student_no],'decision':'approved','class_name':'QA'},admin=True)
        bundle = call('bundle',{},receipt)
        assert bundle['api']==f'https://localhost:{tls}'
        device = {'device_id':str(uuid.uuid4()),'device_key':str(uuid.uuid4())}
        issued = call('activate',device,bundle['activation'])
        assert issued['ip']==f'10.144.77.{2+student_no}' and issued['peer']==f'tcp://127.0.0.1:{mesh}'
        return issued, device, bundle['activation']
    a, device, activation = enroll(1)
    b, *_ = enroll(2)
    if partition:
        control_mesh, dr, df = extra
        b['peer'] = f'tcp://127.0.0.1:{control_mesh}'
    def student(label, issued, rpc, forward):
        state = root/label; state.mkdir()
        return ET['node'](state,label,issued['ip']+'/24',rpc,{'ET_CREDENTIAL':issued['credential']},
            ['--no-listener','--bind-device','false','-p',issued['peer'],'--port-forward',
             f'tcp://127.0.0.1:{forward}/10.144.77.1:{remote_resource}'],network=issued['network_name'])
    def read(port):
        with closing(FIELD['connection'](('127.0.0.1',port),None)) as conn:
            return FIELD['send'](conn)
    def revoke():
        ack = call('revoke',{'id':1},admin=True)
        return ack.get('ok') is True and ack.get('resource_disconnect_verified') is False
    with ExitStack() as live, student('ssh-student-a',a,ar,af), student('ssh-student-b',b,br,bf):
        ET['until'](lambda: read(af)==read(bf)=='reply','both students reach the resource on the SSH host')
        def withdraw():
            if not partition:
                return revoke()
            cut, restore = partition
            cut()
            ET['until'](lambda: read(af)=='no_reply' and read(bf)=='reply','only student A loses transport')
            assert revoke(), 'classroom did not acknowledge withdrawal while A was isolated'
            assert read(bf)=='reply'
            restore()
            # Prove that the restored entry works before testing A again.
            admitted, *_ = enroll(3)
            live.enter_context(student('ssh-restored-control',admitted,dr,df))
            ET['until'](lambda: read(df)=='reply','new control reads through the restored SSH entry')
            return True
        result = FIELD['observe'](('127.0.0.1',af),None,withdraw)
        assert result.get('existing')==result.get('fresh')=='no_reply', result
        call('activate',device,activation,status=403)
        with student('ssh-stale-credential',a,cr,cf):
            end = time.monotonic()+15
            while time.monotonic()<end:
                assert read(cf)=='no_reply' and read(bf)=='reply'
                if partition:
                    assert read(af)=='no_reply' and read(df)=='reply'
                time.sleep(.5)
    if partition:
        print('PASS two hosts: A revoked while isolated; restored entry admits new control, denies A and its saved credential')
    else:
        print('PASS two hosts: HTTPS approval and activation; existing, fresh and stale-credential data paths denied; control still reads')


def host(alias, linux, caddy, partition=False):
    assert ET['CORE'] and ET['CLI'], 'Native EasyTier CLI/core required on PATH'
    assert re.fullmatch(r'[A-Za-z0-9][A-Za-z0-9._-]*',alias), 'Supply an authorized SSH host alias'
    ssh = ['ssh','-T','-oBatchMode=yes','-oConnectTimeout=5','-oForwardAgent=no','-oForwardX11=no','-oControlPath=none']
    base = [*ssh,'-oClearAllForwardings=yes',alias]
    with tempfile.TemporaryDirectory(prefix='course-ssh-',dir='/tmp') as tmp, ExitStack() as stack:
        root = Path(tmp); payload = root/'payload'; payload.mkdir()
        stage(payload, linux, caddy)
        runpy.run_path(str(HERE/'check-https.py'))['certificates'](root)
        for name in ('leaf.key','leaf.pem','ca.pem'):
            shutil.copyfile(root/name,payload/name)
        ports = ET['local_ports'](11 if partition else 8); mesh,tls,*_ = ports
        cfg = dict(mesh=mesh,tls=tls,admin=secrets.token_hex(32))
        (payload/'fixture.json').write_text(json.dumps(cfg))
        archive = root/'payload.tar.gz'
        with tarfile.open(archive,'w:gz') as out:
            for path in payload.iterdir(): out.add(path, arcname=path.name)
        dest = subprocess.check_output([*base,'test "$(id -u)" -ne 0 && mktemp -d /tmp/course-ssh.XXXXXXXX'],timeout=10,text=True).strip()
        assert re.fullmatch(r'/tmp/course-ssh\.[A-Za-z0-9]+',dest)
        stack.callback(subprocess.run,[*base,f'rm -rf -- {dest}'],timeout=10,check=True)
        with archive.open('rb') as stream:
            subprocess.run([*base,f'umask 077; tar -xzf - -C {dest}'],stdin=stream,timeout=90,check=True)
        guest = stack.enter_context(process([*base,f'umask 077; python3 {dest}/check-ssh-mesh.py --guest'],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE))
        if not select.select([guest.stdout],[],[],45)[0] or not (line := guest.stdout.readline()):
            raise RuntimeError('Remote fixture did not become ready')
        remote_mesh, remote_tls, remote_resource = json.loads(line)
        assert all(isinstance(p,int) and 1024<=p<=65535 for p in (remote_mesh,remote_tls,remote_resource))
        @contextmanager
        def tunnel(name, *forwards):
            control = root/name
            # Start without inherited forwards; add only the specified loopback forwards.
            try:
                with process([*ssh,'-M','-S',control,'-N','-oClearAllForwardings=yes',alias],stdin=subprocess.DEVNULL) as p:
                    ET['until'](lambda: p.poll() is None and control.is_socket(),'private SSH control socket',10)
                    args = [arg for local,remote in forwards for arg in ('-L',f'127.0.0.1:{local}:127.0.0.1:{remote}')]
                    subprocess.run(['ssh','-F','/dev/null','-S',control,'-O','forward','-oExitOnForwardFailure=yes',
                        *args,alias],timeout=10,check=True)
                    yield p
            finally:
                control.unlink(missing_ok=True)
        control_mesh = ports[8] if partition else mesh
        transport = stack.enter_context(tunnel('ssh.sock',(control_mesh,remote_mesh),(tls,remote_tls)))
        fault = None
        if partition:
            isolated = stack.enter_context(ExitStack())
            def restore():
                isolated.enter_context(tunnel('student.sock',(mesh,remote_mesh)))
            restore()
            fault = isolated.close, restore
        probe = [sys.executable,payload/'check-classroom-origin.py',f'https://localhost:{tls}',
                 '--ca',root/'ca.pem','--course','ssh-qa']
        ET['until'](lambda: transport.poll() is None and subprocess.run(probe,capture_output=True,timeout=10).returncode==0,
                    'TLS, anonymous teacher routes and private paths through SSH',10)
        print('PASS two hosts: packaged HTTPS preflight over SSH',flush=True)
        def call(route, data, bearer=None, status=200, admin=False):
            with socket_https(tls,root/'ca.pem') as conn:
                headers = {'Content-Type':'application/json'}
                if token := (cfg['admin'] if admin else bearer): headers['Authorization'] = 'Bearer '+token
                conn.request('POST','/api/'+route,json.dumps(data),headers)
                response = conn.getresponse()
                assert response.status==status, (route,response.status,status)
                return json.loads(response.read())
        ET['ENV'].update(HOME=str(root), XDG_DATA_HOME=str(root), XDG_CONFIG_HOME=str(root), XDG_CACHE_HOME=str(root))
        verify(call,root,ports,remote_resource,fault)
        guest.stdin.close()
        if guest.wait(timeout=10): raise RuntimeError('Remote fixture cleanup failed')


if __name__=='__main__':
    if not __debug__: sys.exit('assertions required')
    if sys.argv[1:]==['--guest']:
        try:
            guest()
        except Exception as exc:
            lines = [frame.lineno for frame in traceback.extract_tb(exc.__traceback__) if frame.filename==__file__]
            print(f'Remote fixture failed: {type(exc).__name__} at {lines}',file=sys.stderr)
            sys.exit(1)
    else:
        parser = argparse.ArgumentParser(description=__doc__)
        parser.add_argument('alias'); parser.add_argument('linux_easytier',type=Path); parser.add_argument('linux_caddy',type=Path)
        parser.add_argument('--partition',action='store_true',help='revoke while student A is disconnected, then restore its transport')
        args = parser.parse_args()
        host(args.alias,args.linux_easytier,args.linux_caddy,args.partition)
