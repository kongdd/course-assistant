"""Probe an authorized test course's .1:18080 HTTP fixture, never real files or credentials."""
import argparse
from contextlib import closing
from http.client import HTTPConnection, HTTPException, NotConnected
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from ipaddress import IPv4Address
import json
import re
from time import monotonic, sleep
from uuid import uuid4

TEACHER = ('10.144.77.1', 18080)


class Resource(BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'

    def setup(self):
        self.request.settimeout(120)  # Long enough for the operator, never keep idle sessions forever.
        super().setup()

    def do_GET(self):
        if not re.fullmatch('/probe/[a-f0-9]{32}', self.path):
            self.send_error(404)
            return
        data = ('course-path-v1:'+self.path).encode('ascii')
        self.send_response(200)
        self.send_header('Content-Length', str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def log_message(self, *_):
        pass


def send(conn):
    """A wrong response is inconclusive, never evidence that access was denied."""
    path = '/probe/'+uuid4().hex
    try:
        conn.request('GET', path)
        r = conn.getresponse()
        if r.status == 200 and r.read(129) == ('course-path-v1:'+path).encode('ascii'):
            return 'reply'
        return 'unexpected_response'
    except (OSError, NotConnected):
        conn.close()
        return 'no_reply'
    except HTTPException:
        return 'unexpected_response'


def connection(address, source):
    return HTTPConnection(*address, timeout=2, source_address=(source,0) if source else None)


def observe(address, source, ready, seconds=20):
    with closing(connection(address,source)) as old:
        with closing(connection(address,source)) as control:
            if send(old)!='reply' or old.sock is None or send(control)!='reply':
                return {'result':'no_baseline'}
        old.auto_open = False  # Do not reconnect this exact socket after any failure.
        if not ready(): return {'result':'no_ack_marker'}
        start = monotonic()
        existing = 'reply'
        while True:
            if existing=='reply': existing=send(old)
            with closing(connection(address,source)) as new:
                fresh=send(new)
            if (existing!='reply' and fresh!='reply' or 'unexpected_response' in (existing,fresh)
                or monotonic()-start >= seconds):
                break
            sleep(.25)
        return {'result':'sampled','existing':existing,'fresh':fresh,'elapsed_ms':round(1000*(monotonic()-start))}


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('action',choices=('serve','read','observe'))
    p.add_argument('--source',type=IPv4Address,help='student lease for source-bound probes (required for observe)')
    args=p.parse_args()
    ip = args.source
    if (ip and not IPv4Address('10.144.77.3') <= ip <= IPv4Address('10.144.77.254') or
        (args.action=='serve' and ip) or (args.action=='observe' and not ip)):
        p.error('use a student course lease, required for observe and not used for serve')
    if args.action=='serve':
        with ThreadingHTTPServer(TEACHER,Resource) as server:
            print('Test resource listening on 10.144.77.1:18080; Ctrl+C to stop.',flush=True)
            try: server.serve_forever()
            except KeyboardInterrupt: pass
        return 0
    if args.action=='read':
        with closing(connection(TEACHER,str(ip) if ip else None)) as conn:
            result=send(conn)
        print(json.dumps({'read':result}))
        return {'reply':0,'no_reply':1}.get(result,2)
    def ready():
        print('Existing and fresh requests verified. Press Enter after teacher confirms issuer ACK.',flush=True)
        try: return input()==''
        except EOFError: return False
    result=observe(TEACHER,str(ip),ready)
    print(json.dumps(result))
    return 0 if result.get('existing')==result.get('fresh')=='no_reply' else 1


if __name__=='__main__':
    raise SystemExit(main())
