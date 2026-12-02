"""Issue/revoke the sole teacher device profile via the dedicated issuer's local RPC. Python 3.11+."""
import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile
import time
import tomllib
from urllib.parse import urlsplit
from uuid import NAMESPACE_URL, UUID, uuid5


class Refused(Exception):
    pass


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--cli', type=Path, default=Path('/usr/local/lib/course-assistant/easytier-cli'))
    parser.add_argument('--rpc-port', type=int, default=18121)
    parser.add_argument('--instance-id',type=UUID,required=True,help='persistent UUID from the verified issuer configuration')
    sub = parser.add_subparsers(dest='action', required=True)
    issue = sub.add_parser('issue'); issue.add_argument('peer'); issue.add_argument('out', type=Path)
    sub.add_parser('revoke')
    args = parser.parse_args()
    if not args.cli.is_absolute() or not 0 < args.rpc_port < 65536 or args.instance_id.version!=4:
        raise Refused('Require a trusted absolute CLI, a loopback RPC port and the issuer UUIDv4.')
    instance = str(args.instance_id)

    def rpc(*cmd):
        result = subprocess.run([args.cli,'-p',f'127.0.0.1:{args.rpc_port}','-i',instance,'-o','json',*cmd], env={},
            stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, timeout=6, check=True)
        return json.loads(result.stdout)

    info = rpc('node','info')
    cfg = tomllib.loads(info['config'])
    if not (info['inst_id']==instance and info['hostname']=='course-issuer' and info['ipv4_addr']=='10.144.77.2/24'
            and cfg['flags'].get('private_mode') is True and cfg['secure_mode'].get('enabled') is True):
        raise Refused('Not the dedicated secure/private course issuer at .2.')
    network = cfg['network_identity']['network_name']
    # Same ID on retry, including after a lost response. No student grant or lease is modified.
    key = str(uuid5(NAMESPACE_URL,'course-assistant:teacher-device:'+network))
    if args.action=='revoke':
        ack = rpc('credential','revoke',key)
        if ack not in ({},{'success':False},{'success':True}):
            raise Refused('Unexpected issuer reply. Retry on the same issuer.')
        listing = rpc('credential','list')
        if listing!={} and not (isinstance(listing['credentials'],list) and
                all(str(UUID(r['credential_id']))!=key for r in listing['credentials'])):
            raise Refused('Issuer has not confirmed removal. Retry on the same issuer.')
        print('Teacher grant absent on issuer. Verify loss of resource access separately.')
        return

    uri = urlsplit(args.peer)
    if not re.fullmatch(r'(?:tcp|udp)://[A-Za-z0-9.\[\]:-]+',args.peer) or not uri.hostname or not uri.port:
        raise Refused('Expected a tcp:// or udp:// course entry with an explicit port.')
    directory = args.out.parent.stat()
    if os.path.lexists(args.out) or directory.st_uid!=os.geteuid() or directory.st_mode & 0o077:
        raise Refused('Choose a new file in a private directory owned by this operator (0700).')
    policy = Path(__file__).with_name('teacher-resource.toml').read_text()
    with tempfile.NamedTemporaryFile(mode='w',dir=args.out.parent,encoding='utf-8') as tmp:
        grant = rpc('credential','generate','--credential-id',key,'--ttl','7200','--reusable','false','--groups','course-teacher')
        if grant['credential_id']!=key or not re.fullmatch(r'[A-Za-z0-9+/]{43}=',grant['credential_secret']):
            raise Refused('Unexpected grant. Run revoke before distributing any file.')
        rows = [r for r in rpc('credential','list')['credentials'] if r['credential_id']==key]
        if (len(rows)!=1 or rows[0].get('reusable') is not False or rows[0].get('allow_relay')
                or rows[0].get('allowed_proxy_cidrs') or rows[0].get('groups')!=['course-teacher']
                or not 0 < int(grant['expiry_unix'])-int(time.time()) <= 7200):
            raise Refused('Existing teacher grant does not match the course policy. Verify and revoke it first.')
        tmp.write(f'hostname = "course-teacher"\nipv4 = "10.144.77.1/24"\nlisteners = []\n'
            f'[[peer]]\nuri = {json.dumps(args.peer)}\n[network_identity]\nnetwork_name = {json.dumps(network,ensure_ascii=False)}\n'
            f'[secure_mode]\nenabled = true\nlocal_private_key = "{grant["credential_secret"]}"\n'
            '[flags]\nprivate_mode = true\nenable_ipv6 = false\ndisable_upnp = true\n\n'+policy)
        tmp.flush(); os.fsync(tmp.fileno()); os.link(tmp.name,args.out)  # atomic publication, no overwrite
    print('Private teacher profile written. Transfer only to the designated teacher device.')


if __name__=='__main__':
    try: main()
    except Refused as exc: raise SystemExit(str(exc)) from None
    except (OSError,KeyError,TypeError,ValueError,subprocess.SubprocessError):
        raise SystemExit('Issuer or profile operation failed. Check inputs and permissions; retry or revoke on the same issuer.') from None
