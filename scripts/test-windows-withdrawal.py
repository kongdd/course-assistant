"""Exercise the PowerShell withdrawal client against the exact HTTP fixture on localhost."""
import json
from pathlib import Path
import queue
import runpy
import subprocess
import sys
import threading

HERE = Path(__file__).resolve().parent
FIELD = runpy.run_path(str(HERE/'check-withdrawal-path.py'))


class Resource(FIELD['Resource']):
    def do_GET(self):
        self.server.requests.append(self.client_address[1])
        mode = self.server.mode
        if mode == 'drop':
            self.close_connection = True  # Close this socket without sending any response bytes.
        elif mode == 'wrong':
            self.send_error(403)
        elif mode == 'partial':
            self.connection.sendall(b'HTTP/1.1 200')
            self.close_connection = True
        else:
            super().do_GET()


def check(powershell):
    with FIELD['ThreadingHTTPServer'](('127.0.0.1',0), Resource) as web:
        thread = threading.Thread(target=web.serve_forever,daemon=True)
        thread.start()
        web.mode = 'reply'; web.requests = []
        cmd = [powershell,'-NoLogo','-NoProfile','-File',str(HERE/'check-windows-withdrawal.ps1')]
        fixture = ['-LoopbackPort',str(web.server_port)]
        try:
            def run(*args,code):
                p = subprocess.run([*cmd,*args],stdin=subprocess.DEVNULL,capture_output=True,timeout=10)
                assert p.returncode==code, (p.returncode,p.stdout,p.stderr)
                return json.loads(p.stdout)
            assert run('-Mode','observe',code=2)=={'result':'invalid_source'}
            assert run('-Mode','observe','-Source','10.144.77.2',code=2)=={'result':'invalid_source'}
            assert run('-Mode','read',*fixture,code=0)=={'read':'reply'}
            assert run('-Mode','observe',*fixture,code=1)=={'result':'no_ack_marker'}
            for mode in ('wrong','partial'):
                web.mode = mode
                assert run('-Mode','read',*fixture,code=2)=={'read':'unexpected_response'}
                assert run('-Mode','observe',*fixture,code=1)=={'result':'no_baseline'}
            for mode,code,expected in [('wrong',1,'unexpected_response'),('drop',0,'no_reply')]:
                web.mode = 'reply'; web.requests.clear()
                with subprocess.Popen([*cmd,'-Mode','observe',*fixture],stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                      stderr=subprocess.PIPE,text=True) as p:
                    q = queue.Queue()
                    threading.Thread(target=lambda:q.put(p.stderr.readline()),daemon=True).start()
                    try:
                        assert 'issuer ACK' in q.get(timeout=10)
                        assert len(web.requests)==2 and web.requests[0]!=web.requests[1]
                        web.mode = mode
                        out,_ = p.communicate('\n',timeout=10)
                        status = json.loads(out)
                        assert p.returncode==code and status['existing']==status['fresh']==expected, (p.returncode,out)
                        assert len(web.requests)==4 and web.requests[2]==web.requests[0]
                        assert web.requests[3] not in web.requests[:2], 'fresh request did not use a new TCP socket'
                    finally:
                        if p.poll() is None:
                            p.kill(); p.wait()
            print('PASS: PowerShell probe reused only the original socket and distinguished no reply from wrong/partial HTTP.')
        finally:
            web.shutdown(); thread.join()


if __name__=='__main__':
    if not __debug__: sys.exit('assertions required')
    check(sys.argv[1])
