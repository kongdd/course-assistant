"""Local EasyTier 2.7.1 grant/revoke acceptance probe (no TUN, no shared secrets on argv)."""
import contextlib
import json
import os
from pathlib import Path
import secrets
import shutil
import socket
import subprocess
import tempfile
import threading
import time
from http.client import HTTPConnection, HTTPException
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from uuid import uuid4

CORE, CLI = (shutil.which('easytier-' + tool) for tool in ('core', 'cli'))
NET = 'course-test-' + uuid4().hex
SECRET, CONTENT = secrets.token_hex(32), secrets.token_hex(12).encode()
ENV = {k: v for k, v in os.environ.items() if not k.startswith('ET_')}


class Resource(BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'

    def do_GET(self):
        payload = getattr(self.server, 'marker', CONTENT) + self.path.encode('ascii')
        self.send_response(200)
        self.send_header('Content-Length', str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)

    def log_message(self, *_):
        pass


def local_ports(count):
    with contextlib.ExitStack() as stack:
        sockets = [stack.enter_context(socket.socket()) for _ in range(count)]
        for s in sockets:
            s.bind(('127.0.0.1', 0))
        return [s.getsockname()[1] for s in sockets]


def cli(port, *args, binary=None):
    cmd = [binary or CLI, '-p', f'127.0.0.1:{port}', '-o', 'json', *args]
    r = subprocess.run(cmd, capture_output=True, timeout=4, env=ENV)
    if r.returncode:
        raise RuntimeError('management command unavailable: ' + args[0])
    return json.loads(r.stdout)


def until(test, description, seconds=25):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if test():
            return
        time.sleep(.25)
    raise RuntimeError('timeout: ' + description)


@contextlib.contextmanager
def node(path, host, ip, rpc, secret_env, args, *, core=None, client=None, network=NET):
    env = dict(ENV, ET_NETWORK_NAME=network, **secret_env)
    cmd = [core or CORE, '--hostname', host, '--state-dir', str(path), '--machine-id', host,
           '--secure-mode', '--private-mode', '--no-tun', '--disable-p2p', '--disable-upnp',
           '--disable-ipv6', '--stun-servers', '--tcp-stun-servers', '--disable-tcp-hole-punching',
           '--disable-udp-hole-punching', '-i', ip, '-r', f'127.0.0.1:{rpc}', *args]
    with subprocess.Popen(cmd, cwd=path, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) as p:
        try:
            def ready():
                if p.poll() is not None:
                    raise RuntimeError(host + ' exited during startup')
                try:
                    return any(n['hostname'] == host and n['cost'] == 'Local' for n in cli(rpc, 'peer', binary=client))
                except (RuntimeError, subprocess.TimeoutExpired):
                    return False
            until(ready, host + ' management readiness', 20)
            yield
        finally:
            if p.poll() is None:
                p.terminate()
                try:
                    p.wait(3)
                except subprocess.TimeoutExpired:
                    p.kill()


def fetch(forward, marker=CONTENT):
    # Fresh TCP connection each time; never use environment proxy settings.
    try:
        with socket.create_connection(('127.0.0.1', forward), timeout=1) as s:
            s.sendall(b'GET / HTTP/1.0\r\nHost: test\r\n\r\n')
            with s.makefile('rb') as f:
                return f.read(2048).endswith(marker + b'/')
    except OSError:
        return False


def check(student_bin=None):
    if not (CORE and CLI):
        raise RuntimeError('easytier-core and easytier-cli required on PATH')
    with tempfile.TemporaryDirectory(prefix='course-credential-') as tmp, ThreadingHTTPServer(('127.0.0.1', 0), Resource) as web:
        root = Path(tmp)
        for name in ('teacher', 'student', 'observer'):
            (root / name).mkdir()
        threading.Thread(target=web.serve_forever, daemon=True).start()
        rpc, listen, student_rpc, forward, observer_rpc, observer_forward = local_ports(6)
        web_port = web.server_port
        def student(credential, who='student', ip='10.249.91.3/24', mgmt=student_rpc, local=forward):
            return node(root/who, who, ip, mgmt, {'ET_CREDENTIAL':credential},
                        ['--no-listener','-p',f'tcp://127.0.0.1:{listen}', '--port-forward',
                         f'tcp://127.0.0.1:{local}/10.249.91.1:{web_port}'],
                        core=student_bin/'easytier-core' if student_bin else None,
                        client=student_bin/'easytier-cli' if student_bin else None)
        def joined():
            return any(n['hostname']=='student' and n['cost']=='p2p' for n in cli(rpc,'peer'))
        def denied(seconds):
            # Keep checking; a briefly disconnected or unready client is not evidence of revocation.
            end=time.monotonic()+seconds
            while time.monotonic()<end:
                if joined() or fetch(forward):
                    raise RuntimeError('revoked credential still accepted')
                time.sleep(.4)
        try:
            with node(root/'teacher','teacher','10.249.91.1/24',rpc,{'ET_NETWORK_SECRET':SECRET},
                      ['-l',f'tcp://127.0.0.1:{listen}','--credential-file',str(root/'teacher'/'creds.json'),'--tcp-whitelist',str(web_port)]), contextlib.ExitStack() as clients:
                second = cli(rpc, 'credential', 'generate', '--ttl','300','--reusable','false')
                clients.enter_context(student(second['credential_secret'],'observer','10.249.91.4/24',observer_rpc,observer_forward))
                until(lambda: fetch(observer_forward), 'second student resource access before revoke')
                cred=cli(rpc,'credential','generate','--ttl','300','--reusable','false')
                with student(cred['credential_secret']):
                    until(joined,'authenticated student')
                    until(lambda:fetch(forward),'read course resource through authenticated virtual network')
                    print('PASS: granted student can fetch isolated course resource',flush=True)
                    with contextlib.closing(HTTPConnection('127.0.0.1', forward, timeout=2)) as stream:
                        stream.request('GET','/before')
                        if stream.getresponse().read() != CONTENT + b'/before' or stream.sock is None:
                            raise RuntimeError('persistent connection positive control failed')
                        stream.auto_open = False  # Never reconnect this existing TCP session.
                        if not cli(rpc,'credential','revoke',cred['credential_id']).get('success'):
                            raise RuntimeError('revoke failed')
                        until(lambda:not joined(),'drop existing peer')
                        challenge = '/' + secrets.token_hex(8)
                        try:
                            stream.request('GET',challenge)
                            if stream.getresponse().read() == CONTENT + challenge.encode():
                                raise RuntimeError('existing session still accesses resource after revoke')
                        except (OSError, HTTPException):
                            pass
                        denied(5)
                    print('PASS: open TCP session lost access after revocation',flush=True)
                with student(cred['credential_secret']):
                    denied(8)
                if not fetch(observer_forward):
                    raise RuntimeError('revocation disrupted the other authorized student')
                print('PASS: other authorized student retains resource access',flush=True)
                # Positive control after denial: same path and resource still function.
                replacement=cli(rpc,'credential','generate','--ttl','300','--reusable','false')
                with student(replacement['credential_secret']):
                    until(lambda:joined() and fetch(forward),'replacement credential positive control')
                print('PASS: revoked peer removed, old credential denied after restart; fresh grant works')
        finally:
            web.shutdown()


if __name__ == '__main__':
    import argparse
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--student-bin', type=Path, help='test a different native core/CLI against the issuer on PATH')
    directory = parser.parse_args().student_bin
    check(directory.resolve() if directory else None)
