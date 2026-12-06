"""Isolated Unix acceptance test: real Caddy TLS -> classroom -> join -> EasyTier -> HTTP.
Usage: python3 scripts/check-https.py /path/to/debug/classroom (join in same directory).
Needs openssl, caddy, easytier-core and easytier-cli. No OS trust, TUN or public listeners.
"""
import contextlib
import json
import os
from pathlib import Path
import runpy
import secrets
import shlex
import shutil
import signal
import ssl
import sqlite3
import subprocess
import sys
import tempfile
import threading
import tomllib
from uuid import uuid4
from http.client import HTTPSConnection

ET = runpy.run_path(str(Path(__file__).with_name('check-credentials.py')))
ROOT = Path(__file__).resolve().parents[1]


def certificates(root):
    def run(*args):
        subprocess.run(['openssl', *args], cwd=root, check=True, capture_output=True, timeout=10)
    run('req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-days', '1', '-subj', '/CN=Temporary course CA',
        '-addext', 'basicConstraints=critical,CA:TRUE', '-addext', 'keyUsage=critical,keyCertSign',
        '-keyout', 'ca.key', '-out', 'ca.pem')
    run('req', '-new', '-newkey', 'rsa:2048', '-nodes', '-subj', '/CN=localhost', '-keyout', 'leaf.key', '-out', 'leaf.csr')
    (root/'extensions').write_text('basicConstraints=critical,CA:FALSE\nsubjectAltName=DNS:localhost\nextendedKeyUsage=serverAuth\n')
    run('x509', '-req', '-in', 'leaf.csr', '-CA', 'ca.pem', '-CAkey', 'ca.key', '-CAcreateserial',
        '-days', '1', '-extfile', 'extensions', '-out', 'leaf.pem')


@contextlib.contextmanager
def process(cmd, env, cwd, log):
    with log.open('w') as out, subprocess.Popen(cmd, env=env, cwd=cwd, start_new_session=True,
            stdin=subprocess.PIPE, stdout=out, stderr=out) as p:
        try:
            yield p
        finally:
            # The launcher normally reaps core on Q. Also clean up on failed assertions.
            with contextlib.suppress(ProcessLookupError): os.killpg(p.pid, signal.SIGTERM)
            try: p.wait(timeout=3)
            except subprocess.TimeoutExpired: os.killpg(p.pid, signal.SIGKILL)


def check(binary):
    caddy = shutil.which('caddy')
    if not all([caddy, ET['CORE'], ET['CLI']]): raise SystemExit('caddy and EasyTier CLI/core required on PATH')
    with tempfile.TemporaryDirectory(prefix='course-https-') as tmp, contextlib.ExitStack() as stack:
        root = Path(tmp); package = root/'package'; package.mkdir()
        certificates(root)
        rpc, mesh, backend, tls, misrouted, forward = ET['local_ports'](6)
        host = f'localhost:{tls}'; origin = f'https://{host}'; peer = f'tcp://127.0.0.1:{mesh}'
        admin = secrets.token_hex(32)
        env = {k:v for k,v in ET['ENV'].items() if not k.startswith('COURSE_') and not k.lower().endswith('_proxy')}
        env.update(HOME=tmp, XDG_DATA_HOME=tmp, XDG_CONFIG_HOME=tmp, XDG_CACHE_HOME=tmp, NO_PROXY='*')
        trusted = ssl.create_default_context(cafile=str(root/'ca.pem'))
        web = stack.enter_context(ET['ThreadingHTTPServer'](('127.0.0.1', 0), ET['Resource']))
        threading.Thread(target=web.serve_forever, daemon=True).start(); stack.callback(web.shutdown)
        teacher = stack.enter_context(contextlib.ExitStack())
        issuer_id=str(uuid4()); issuer_cfg=root/'issuer-id.toml'
        issuer_cfg.write_text(f'instance_id = "{issuer_id}"\n')
        def start_teacher():
            teacher.enter_context(ET['node'](root, 'teacher', '10.144.77.1/24', rpc, {'ET_NETWORK_SECRET':ET['SECRET']},
                ['--config-file',str(issuer_cfg),'--instance-name',ET['NET'],'--bind-device','false','-l',peer,'--credential-file',str(root/'credentials'),'--tcp-whitelist',str(web.server_port)]))
        start_teacher()
        issuer_cli=root/'issuer-cli'; issuer_cli.symlink_to(ET['CLI'])
        classroom = dict(env, COURSE_WEB_LISTEN=f'127.0.0.1:{backend}', COURSE_WEB_HOST=host, COURSE_NAME='TLS',
            COURSE_WEB_DB=str(root/'db'), COURSE_ADMIN_RPC=f'127.0.0.1:{rpc}', COURSE_CLASSROOM_URL=origin,
            COURSE_EASYTIER_CLI=str(issuer_cli), COURSE_PEER=peer, ET_NETWORK_NAME=ET['NET'], COURSE_TEACHER_TOKEN=admin,
            COURSE_ISSUER_INSTANCE_ID=issuer_id)
        service=stack.enter_context(contextlib.ExitStack())
        def start_service(): service.enter_context(process([binary],classroom,root,root/'classroom.log'))
        start_service()
        template = (ROOT/'deploy/Caddyfile.managed.example').read_text()
        site = template.replace('classroom.example.com {',f'{origin} {{\n    bind 127.0.0.1\n    tls leaf.pem leaf.key').replace('127.0.0.1:18119',f'127.0.0.1:{backend}')
        wrong_origin = f'https://localhost:{misrouted}'
        fixture = site.replace(origin,wrong_origin,1).replace(f'reverse_proxy 127.0.0.1:{backend}',
            f'reverse_proxy 127.0.0.1:{backend} {{\n header_up Host {host}\n}}').replace('respond 404',
            'respond /internal/lease-authority "fixture route exposed" 200\n    respond 404')
        (root/'Caddyfile').write_text('{\n admin off\n auto_https off\n skip_install_trust\n default_sni localhost\n}\n'+site+'\n'+fixture)
        stack.enter_context(process([caddy,'run','--config','Caddyfile'], env, root, root/'caddy.log'))

        def http(path, data=None, token=None, status=200):
            with contextlib.closing(HTTPSConnection('localhost',tls,context=trusted,timeout=3)) as c:
                headers = {'Content-Type':'application/json'}
                if token: headers['Authorization']='Bearer '+token
                c.request('GET' if data is None else 'POST',path,None if data is None else json.dumps(data),headers)
                r = c.getresponse()
                if r.status!=status: raise RuntimeError(f'{path}: expected {status}, got {r.status}')
                return r.read()
        def ready():
            try: return json.loads(http('/api/course'))['course']=='TLS'
            except (OSError,RuntimeError): return False
        ET['until'](ready, 'isolated HTTPS proxy and classroom readiness', 10)
        assert b'id="teacher"' in http('/teacher')
        def preflight(url, *args, code=0):
            p=subprocess.run([sys.executable,ROOT/'scripts/check-classroom-origin.py',url,*args],cwd=root,
                env=dict(env,HTTPS_PROXY='http://127.0.0.1:1',NO_PROXY=''),capture_output=True,timeout=25)
            assert p.returncode==code and not p.stderr, 'HTTPS preflight contract mismatch'
            return json.loads(p.stdout)
        ca=('--ca',root/'ca.pem')
        report=preflight(origin,*ca,'--course','TLS')
        assert report['ok'] and [r['status'] for r in report['checks']]==[200,401,401,404,404,404]
        assert preflight(origin,code=1)['checks'][0]['error']=='tls_identity'
        assert preflight(f'https://127.0.0.1:{tls}',*ca,code=1)['checks'][0]['error']=='tls_identity'
        assert preflight(origin,*ca,'--course','other',code=1)['checks'][0]['error']=='unexpected_course'
        assert preflight('http://localhost',code=2)=={'ok':False,'error':'invalid_origin_or_ca'}
        exposed=preflight(wrong_origin,*ca,code=1)['checks'][-1]
        assert exposed=={'method':'GET','path':'/internal/lease-authority','expected_status':404,'status':200,'error':'unexpected_status'}
        print('PASS: classroom HTTPS preflight rejected wrong CA, hostname, course, cleartext and an exposed fixture route',flush=True)
        # Local classroom traffic must work even without a NO_PROXY exception.
        dead_proxy=dict(HTTPS_PROXY='http://127.0.0.1:1', HTTP_PROXY='http://127.0.0.1:1', NO_PROXY='')
        cli_dir=root/'agent'; cli_dir.mkdir()
        cli=cli_dir/'course-cli'; shutil.copy2(binary.with_name('course-cli'),cli)
        def agent(cmd,body=None,teacher=None,receipt=None,code=0,apply_key=None):
            cfg=dict(env,COURSE_CLI_URL=origin,**dead_proxy)
            if apply_key: cfg['COURSE_CLI_APPLY_KEY']=apply_key
            if teacher: cfg['COURSE_CLI_TEACHER_TOKEN']=teacher
            if receipt: cfg['COURSE_CLI_RECEIPT']=receipt
            p=subprocess.run([cli,cmd],env=cfg,input=json.dumps(body) if body is not None else '',text=True,
                             capture_output=True,timeout=12)
            assert p.returncode==code and not (p.stdout if code else p.stderr), 'CLI result/stream mismatch: '+cmd
            return json.loads(p.stderr if code else p.stdout)
        assert agent('course',code=1)=={'error':'transport_or_tls'}
        shutil.copy2(root/'ca.pem',cli_dir/'course-ca.pem')
        assert agent('course')=={'course':'TLS','managed':True}
        assert agent('requests',code=2)=={'error':'credential_required'}
        assert agent('requests',teacher='wrong-key',code=1)=={'error':'unauthorized','status':401}
        form={'course':'TLS','name':'Test','class_name':'A','student_no':'1'}; key=str(uuid4())
        assert agent('apply-once',form,code=2)=={'error':'credential_required'}
        assert agent('apply-once',form,code=1,apply_key='invalid')['status']==400
        agent('apply-once',form,apply_key=key)  # Discard the first successful reply, as after a transport loss.
        receipt=agent('apply-once',form,apply_key=key)['receipt']
        assert agent('apply-once',form,apply_key=str(uuid4()),code=1)=={'status':409,'error':'duplicate'}
        assert agent('apply-once',dict(form,name='Changed'),apply_key=key,code=1)=={'status':409,'error':'conflict'}
        assert len(agent('requests',teacher=admin)['rows'])==1
        legacy_form=dict(form,student_no='2'); agent('apply',legacy_form)
        assert agent('apply-once',legacy_form,apply_key=str(uuid4()),code=1)=={'status':409,'error':'duplicate'}
        assert agent('status',receipt=receipt)['status']=='pending'
        assert agent('bundle',receipt=receipt,code=1)['status']==403
        student=agent('requests',teacher=admin)['rows'][0]
        assert agent('review',{'ids':[student['id']],'class_name':'A','decision':'approved'},teacher=admin)=={'updated':1}
        bundle=agent('bundle',receipt=receipt); assert bundle['api']==origin
        shutil.copy2(binary.with_name('join'),package/'join'); (package/'easytier-cli').symlink_to(ET['CLI'])
        # Keep join's actual IPv4, RPC, peer and credential. Force only lab isolation and a data probe.
        args=[ET['CORE'],'--private-mode','--bind-device','false','--no-tun','--no-listener','--disable-ipv6','--disable-p2p',
            '--stun-servers','--tcp-stun-servers','--disable-tcp-hole-punching','--disable-udp-hole-punching',
            '--hostname','tls-student','--port-forward',f'tcp://127.0.0.1:{forward}/10.144.77.1:{web.server_port}']
        core=package/'easytier-core'; core.write_text('#!/bin/sh\nprev=; for arg do [ "$prev" != --rpc-portal ] || printf %s "$arg" > test-rpc; prev=$arg; done\nexec '+shlex.join(args)+' "$@"\n'); core.chmod(0o700)
        # Positive control for exit isolation: independent mesh, two real processes, separate key and VIPs.
        other_net = 'unrelated-' + secrets.token_hex(12)
        other = root/'unrelated'; other.mkdir(); client = other/'client'; client.mkdir()
        fr, fm, cr, ff = ET['local_ports'](4); fp = f'tcp://127.0.0.1:{fm}'
        keys = other/'keys'; foreign_secret = secrets.token_hex(32)
        stack.enter_context(ET['node'](other, 'unrelated-host', '10.249.92.1/24', fr,
            {'ET_NETWORK_SECRET':foreign_secret}, ['--bind-device','false','-l',fp,'--credential-file',str(keys),'--tcp-whitelist',str(web.server_port)],network=other_net))
        grant = ET['cli'](fr,'credential','generate','--ttl','300','--reusable','false')
        stack.enter_context(ET['node'](client, 'unrelated-client', '10.249.92.3/24', cr,
            {'ET_CREDENTIAL':grant['credential_secret']}, ['--bind-device','false','--no-listener','-p',fp,'--port-forward',
            f'tcp://127.0.0.1:{ff}/10.249.92.1:{web.server_port}'],network=other_net))
        ET['until'](lambda:ET['fetch'](ff),'unrelated resource positive control')
        original_keys = keys.read_bytes()
        def unaffected():
            assert keys.read_bytes()==original_keys and ET['fetch'](ff), 'unrelated issuer state or data path changed'
        def activation_file(config):
            path=package/'activation.course'
            if config:
                path.write_text(f"COURSE-ACTIVATION/1\n{config['api']}\n{config['activation']}\n")
            else:
                path.unlink(missing_ok=True)
        def launch(config, managed_only=False):
            activation_file(config)
            # A bogus foreign config would make the real core fail if join inherited ET_*.
            inherited = dict(env, **dead_proxy, ET_CONFIG_FILE=str(other/'missing.toml'), ET_NETWORK_SECRET=foreign_secret,
                ET_STATE_DIR=str(other), ET_CREDENTIAL_FILE=str(keys), ET_NETWORK_NAME=other_net)
            if managed_only: inherited['COURSE_MANAGED_ONLY']='1'
            return process([package/'join'], inherited, package, root/'join.log')
        def denied(config, reason='TLS 验证失败', managed_only=False):
            with launch(config,managed_only) as p:
                ET['until'](lambda:'R 重试，Q 退出' in (root/'join.log').read_text(),'launcher rejected TLS',12)
                p.stdin.write(b'q\n'); p.stdin.flush(); assert p.wait(3)!=0
                result=(root/'join.log').read_text()
                assert reason in result and '已分配' not in result, 'launcher did not report the expected trust failure'
            assert not ET['cli'](rpc,'credential','list').get('credentials'), 'credential issued before trusted activation'
        denied(bundle,'无法读取学生访问规则')
        (package/'student-ingress.toml').write_text('')
        denied(bundle,'学生访问规则与启动器不匹配')
        policy=binary.with_name('student-ingress.toml') if binary.with_name('student-ingress.toml').is_file() else ROOT/'deploy/student-ingress.toml'
        shutil.copy2(policy,package/'student-ingress.toml')
        denied({}, '只接受个人激活文件', True)
        denied(dict(bundle,api=f'http://localhost:{backend}'), '只接受 HTTPS 课堂', True)
        denied(bundle)  # A private server CA is not in the normal public root set.
        (package/'course-ca.pem').write_text('invalid')
        denied(bundle, '课程 CA 格式无效')
        shutil.copy2(root/'ca.pem',package/'course-ca.pem')
        denied(dict(bundle,api=f'http://localhost:{backend}'), '课程 CA 只能用于 HTTPS')
        denied(dict(bundle,api=f'https://127.0.0.1:{tls}'))  # Same server and trusted CA, wrong SAN.
        def recover(p):
            def retry(): p.stdin.write(b'r\n'); p.stdin.flush()
            def fails(reason, issued=0):
                log=root/'join.log'
                ET['until'](lambda:reason in log.read_text(),'A6: '+reason,12)
                assert p.poll() is None and '已分配' not in log.read_text()
                assert not (package/'test-rpc').exists() and not ET['fetch'](forward)
                assert len(ET['cli'](rpc,'credential','list').get('credentials',[]))==issued
            fails('缺少 EasyTier 组件'); (root/'held-core').rename(core); retry()
            fails('授权未通过'); activation_file(bundle)
            service.close(); retry(); fails('网关未能连接后台')
            start_service(); ET['until'](ready,'classroom restarted',10)
            assert agent('apply-once',form,apply_key=key)=={'receipt':receipt,'status':'approved'}
            # Seed ONLY the disposable classroom database; these are fixture leases, not devices.
            with contextlib.closing(sqlite3.connect(root/'db')) as db:
                def leases(): return db.execute('SELECT device,octet FROM leases ORDER BY octet').fetchall()
                seeded=[(f'a6-fixture-{n}',n) for n in range(3,255)]
                assert not leases()
                with db: db.executemany('INSERT INTO leases(device,octet) VALUES(?,?)',seeded)
                retry(); fails('课程地址已用完')
                http('/api/activate',{'device_id':str(uuid4()),'device_key':str(uuid4())},bundle['activation'],409)
                assert leases()==seeded and db.execute('SELECT device,proof FROM bindings').fetchall()==[(None,None)]
                with db: db.execute('DELETE FROM leases WHERE device=? AND octet=?',seeded[0])
                issuer_cli.unlink(); retry(); fails('暂不能发放地址或凭证')
                retained=leases(); bound=db.execute('SELECT device FROM bindings').fetchone()[0]
                assert retained==[(bound,3),*seeded[1:]] and bound and bound!=seeded[0][0]
                issuer_cli.symlink_to(ET['CLI']); core.chmod(0o600); retry(); fails('无法启动 EasyTier',issued=1)
                core.chmod(0o700); retry()
                ET['until'](lambda:ET['fetch'](forward),'same launcher recovered after R while pool full')
                assert p.poll() is None and leases()==retained and len(ET['cli'](rpc,'credential','list')['credentials'])==1
            print('PASS A6: same launcher recovered from missing core, wrong activation, stopped backend, 252 leases, issuer failure and core spawn failure; .3 reached resource without changing other leases')
        actions = ['Q','Ctrl+C','stdin EOF'] + (['SIGHUP'] if sys.platform=='darwin' else [])
        for action in actions:
            first=action=='Q'
            if first: core.rename(root/'held-core')
            with launch(dict(bundle,activation=str(uuid4())) if first else bundle) as p:
                if first: recover(p)
                ET['until'](lambda:ET['fetch'](forward),'isolated course resource before '+action)
                unaffected()
                if action=='Q': p.stdin.write(b'q\n'); p.stdin.flush()
                elif action=='stdin EOF': p.stdin.close()
                else: p.send_signal(signal.SIGHUP if action=='SIGHUP' else signal.SIGINT)
                assert p.wait(5)==0
                ET['until'](lambda:not ET['fetch'](forward) and not any(n['hostname']=='tls-student' for n in ET['cli'](rpc,'peer')), 'course child exited on '+action)
                unaffected()
        with launch(bundle,True) as p:
            ET['until'](lambda: ET['fetch'](forward),'resource through real HTTPS-provisioned join')
            student_rpc=int((package/'test-rpc').read_text().removeprefix('127.0.0.1:'))
            live=tomllib.loads(ET['cli'](student_rpc,'node','info')['config'])
            rules=live['acl']['acl_v1']['chains'][0]
            assert rules['name']=='course-student-in' and rules['default_action']=='Drop'
            assert any(r.get('source_groups')==['course-teacher'] and r['ports']==['21118'] for r in rules['rules'])
            log = root/'join.log'
            assert '已分配 10.144.77.3' in log.read_text()
            teacher.close()
            ET['until'](lambda: '请教师确认课程入口可用' in log.read_text(), 'student diagnosed missing course entry', 40)
            assert not ET['fetch'](forward) and p.poll() is None
            unaffected(); start_teacher()
            ET['until'](lambda: ET['fetch'](forward), 'student resource recovered without retry', 40)
            assert log.read_text().count('正在申请地址')==1 and log.read_text().count('已分配 10.144.77.3')==1
            print('PASS: entry outage diagnosed; restored resource over the same launch and lease without manual retry')
            def raise_hand(): return agent('raise',{},receipt=receipt)['ticket']
            ticket=raise_hand()
            row,=agent('queue',teacher=admin)['rows']
            assert row['ticket']==ticket and 'connect_uri' not in row
            assert agent('cancel',{'ticket':ticket},receipt=receipt)=={'ticket':None}
            ticket=raise_hand()
            assert agent('finish',{'ticket':ticket},teacher=admin)=={'ok':True}
            assert agent('queue',teacher=admin)['rows']==[]
            agent('revoke',{'id':student['id']},teacher=admin)  # Simulate a caller that lost the first success response.
            service.close(); start_service(); ET['until'](ready,'classroom restarted after withdrawal',10)
            assert agent('revoke',{'id':student['id']},teacher=admin)=={'ok':True,'already_revoked':True,'resource_disconnect_verified':False}
            assert agent('status',receipt=receipt)=={'status':'revoked','ticket':None}
            assert agent('apply-once',form,apply_key=key)=={'receipt':receipt,'status':'revoked'}
            assert agent('bundle',receipt=receipt,code=1)=={'status':403,'error':'forbidden'}
            print('PASS course-cli: 12 commands over HTTPS; both application and withdrawal replies recovered after classroom restarts')
            ET['until'](lambda:not any(row['hostname']=='tls-student' for row in ET['cli'](rpc,'peer')), 'peer revoked')
            assert not ET['fetch'](forward)
            p.stdin.write(b'q\n'); p.stdin.flush(); assert p.wait(4)==0
        unaffected()
        print('PASS: '+', '.join(actions)+' removed the course peer and data path; separate mesh still served traffic')
        print('PASS: HTTPS approval and activation via managed Caddy routes; private CA and hostname enforced; real join accessed mesh HTTP resource; revocation cut access')

if __name__=='__main__':
    if not __debug__: sys.exit('assertions required')
    check(Path(sys.argv[1]).resolve())
