"""Check one authorized classroom HTTPS origin. No credentials, redirects or environment proxy."""
import argparse
from contextlib import closing
from http.client import HTTPException, HTTPSConnection
import json
from pathlib import Path
import re
import socket
import ssl
from urllib.parse import urlsplit


ROUTES = (
    ('GET', '/api/course', 200),
    ('GET', '/api/requests', 401),
    ('GET', '/api/queue', 401),
    ('GET', '/internal/leased-octets', 404),
    ('GET', '/internal/lease-authority', 404),
    ('POST', '/v1/lease', 404),  # Empty JSON, no authorization or device ID.
)


def origin(raw):
    if not raw.startswith('https://') or any(ord(c) <= 32 for c in raw) or any(c in raw for c in '#?'):
        raise ValueError('HTTPS origin required')
    uri = urlsplit(raw)
    if not re.fullmatch(r'(?:[A-Za-z0-9.-]+|\[[0-9A-Fa-f:.]+\])(?::[0-9]{1,5})?', uri.netloc) or uri.path not in ('', '/') or uri.port == 0:
        raise ValueError('HTTPS origin required')
    return uri.hostname, uri.port or 443


def check(host, port, trust, expected_course):
    results = []
    for method, path, expected in ROUTES:
        row = {'method': method, 'path': path, 'expected_status': expected}
        with closing(HTTPSConnection(host, port, context=trust, timeout=5)) as conn:
            try:
                body = '{}' if method == 'POST' else None
                conn.request(method, path, body, {'Content-Type': 'application/json'} if body else {})
                response = conn.getresponse()
                row['status'] = response.status
                if response.status != expected:
                    row['error'] = 'unexpected_status'
                elif path == '/api/course':
                    raw = response.read(8193)
                    if len(raw)>8192: raise ValueError('course response too large')
                    data = json.loads(raw) if response.getheader('Content-Type','').split(';',1)[0]=='application/json' else None
                    if not isinstance(data,dict) or data.get('managed') is not True or not isinstance(data.get('course'),str) or not data['course'].strip():
                        row['error'] = 'not_managed_classroom'
                    elif expected_course is not None and data['course'] != expected_course:
                        row['error'] = 'unexpected_course'
            except ssl.SSLCertVerificationError:
                row['error'] = 'tls_identity'
            except socket.gaierror:
                row['error'] = 'dns'
            except (OSError, HTTPException):
                row['error'] = 'transport'
            except (ValueError, RecursionError):
                row['error'] = 'invalid_course_response'
        results.append(row)
        if 'error' in row: break
    return {'ok': len(results)==len(ROUTES) and all('error' not in r for r in results), 'checks': results}


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('url')
    p.add_argument('--course',help='expected public course name')
    p.add_argument('--ca',type=Path,help='replace default trust roots with this approved PEM file')
    args = p.parse_args()
    try:
        host, port = origin(args.url)
        trust = ssl.create_default_context(cafile=args.ca)
    except (ValueError, OSError):
        print(json.dumps({'ok':False,'error':'invalid_origin_or_ca'}))
        return 2
    result = check(host,port,trust,args.course)
    print(json.dumps(result,separators=(',',':')))
    return 0 if result['ok'] else 1


if __name__ == '__main__':
    raise SystemExit(main())
