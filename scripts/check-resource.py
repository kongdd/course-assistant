"""Verify the shipped receiver-side EasyTier policy on an isolated course network, without TUN."""
from contextlib import ExitStack
from pathlib import Path
import runpy
import secrets
import tempfile
import threading

et = runpy.run_path(str(Path(__file__).with_name('check-credentials.py')))


def check(policy):
    with tempfile.TemporaryDirectory(prefix='course-policy-') as tmp, ExitStack() as stack:
        root = Path(tmp)
        for name in ('issuer','teacher','student'):
            (root/name).mkdir()
        def service(port):
            http = stack.enter_context(et['ThreadingHTTPServer'](('127.0.0.1',port),et['Resource']))
            http.marker = secrets.token_hex(16).encode()
            threading.Thread(target=http.serve_forever,daemon=True).start()
            stack.callback(http.shutdown)
            return http.server_port, http.marker
        allowed, yes = service(18080)
        private, no = service(0)
        student_service, back = service(0)
        ir, il, tr, tl, sr, via_allowed, via_private, via_student = et['local_ports'](8)
        entry, direct = (f'tcp://127.0.0.1:{port}' for port in (il,tl))
        node, cli, fetch, until = (et[k] for k in ('node','cli','fetch','until'))
        stack.enter_context(node(root/'issuer','issuer','10.144.77.2/24',ir,{'ET_NETWORK_SECRET':et['SECRET']},
            ['-l',entry,'--credential-file',str(root/'keys')]))
        def grant():
            return {'ET_CREDENTIAL':cli(ir,'credential','generate','--ttl','300','--reusable','false')['credential_secret']}
        teacher_key = grant()
        teacher = stack.enter_context(ExitStack())
        def start(protect, listen):
            teacher.close()
            # Only change the packaged ACL and listener. CLI port whitelists would add extra ACL rules.
            teacher.enter_context(node(root/'teacher','teacher','10.144.77.1/24',tr,teacher_key,
                [*(['-c',str(policy)] if protect else []), *(['-l',direct] if listen else ['--no-listener']),
                 '-p',entry,'--port-forward',
                 f'tcp://127.0.0.1:{via_student}/10.144.77.3:{student_service}']))
        start(False, True)
        stack.enter_context(node(root/'student','student','10.144.77.3/24',sr,grant(),
            ['--no-listener','-p',entry,direct,'--tcp-whitelist',str(student_service),'--port-forward',
             f'tcp://127.0.0.1:{via_allowed}/10.144.77.1:{allowed}', f'tcp://127.0.0.1:{via_private}/10.144.77.1:{private}']))
        def path():
            return next((r['cost'] for r in cli(sr,'peer') if r['ipv4']=='10.144.77.1'),None)
        until(lambda:path()=='p2p' and fetch(via_allowed,yes) and fetch(via_private,no),'unfiltered positive controls')
        for listen, expected in [(True,'p2p'),(False,'relay(2)')]:
            start(True,listen)
            until(lambda:path()==expected and fetch(via_allowed,yes) and fetch(via_student,back),expected+' allowed data and replies')
            def drops():
                return int(cli(tr,'acl','stats')['global'].get('InboundPacketsDropped',0))
            for _ in range(3):
                before = drops()
                assert fetch(private,no), 'private resource itself stopped responding'
                assert not fetch(via_private,no), 'teacher policy did not block private service'
                until(lambda:drops()>before,'receiver counted dropped inbound traffic',5)
                assert fetch(via_allowed,yes), 'course resource also lost access'
            print(f'PASS {expected}: student can read course HTTP, cannot read other live service; teacher-initiated TCP works',flush=True)


if __name__=='__main__':
    import sys
    if not __debug__: sys.exit('assertions required')
    root = Path(__file__).resolve().parents[1]
    check(next(p for p in (root/'deploy/teacher-resource.toml',root/'teacher-resource.toml') if p.is_file()))
