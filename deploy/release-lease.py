"""Check one revoked managed lease. Release is an explicit, local maintenance operation."""
import argparse
from contextlib import closing
import json
from pathlib import Path
import sqlite3
import subprocess
import tomllib
from uuid import UUID


class Refused(Exception):
    pass


def maintain(path, rpc, course, network, instance, student, release=None, verified=False):
    if not course or not network or UUID(instance).version!=4 or student < 1 or bool(release) != verified:
        raise Refused('Release requires both the exact course IP and independent disconnect verification.')
    mode = 'rw' if release else 'ro'  # Never create a missing classroom DB.
    with closing(sqlite3.connect(f'{path.as_uri()}?mode={mode}', uri=True, timeout=2)) as db, db:
        db.execute('PRAGMA trusted_schema=OFF')
        db.execute('BEGIN IMMEDIATE' if release else 'BEGIN')
        authority = db.execute('''SELECT name,network,instance_id FROM enrollment_course
            JOIN course_authority USING(id) JOIN course_issuer_pin USING(id) WHERE id=1
            AND NOT EXISTS(SELECT 1 FROM enrollments WHERE course<>enrollment_course.name)''').fetchone()
        if authority!=(course,network,instance):
            raise Refused('Configured course, network or issuer UUID does not match a single-course classroom database.')
        row = db.execute('''SELECT octet,device,credential_id FROM grants JOIN bindings USING(student)
            JOIN leases USING(device) JOIN enrollments ON id=student WHERE student=? AND phase='revoked'
            AND status='approved' AND NOT EXISTS(SELECT 1 FROM hands WHERE student=?)''', (student,student)).fetchone()
        if not row:
            raise Refused('No bound, revoked lease eligible for this application. Nothing changed.')
        octet, device, grant = row
        ip = f'10.144.77.{octet}'
        if not 3 <= octet <= 254 or (release and ip != release):
            raise Refused('Reserved, out-of-pool or mismatched address. Nothing changed.')
        UUID(device); UUID(grant)
        info = rpc('node','info'); cfg = tomllib.loads(info['config'])
        if not (info['inst_id']==instance and info['hostname']=='course-issuer' and info['ipv4_addr']=='10.144.77.2/24'
                and cfg['network_identity']['network_name']==network and cfg['flags'].get('private_mode') is True
                and cfg['secure_mode'].get('enabled') is True):
            raise Refused('Unexpected issuer identity, network or mode.')
        listing = rpc('credential','list')
        records = [] if listing=={} else listing['credentials']
        if not isinstance(records,list) or any(str(UUID(r['credential_id']))==grant for r in records):
            raise Refused('Issuer still lists the grant or returned an invalid snapshot.')
        peers = rpc('peer')
        if not (isinstance(peers,list) and len(peers)==1 and peers[0]['cost']=='Local'
                and peers[0]['hostname']=='course-issuer' and peers[0]['ipv4']=='10.144.77.2'):
            raise Refused('Cannot confirm an issuer-only maintenance window; keep the lease.')
        if release:
            db.execute('''CREATE TABLE IF NOT EXISTS lease_releases(student INTEGER PRIMARY KEY,
                octet INTEGER NOT NULL, released_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP)''')
            db.execute('INSERT INTO lease_releases(student,octet) VALUES(?,?)',(student,octet))
            if db.execute('DELETE FROM leases WHERE device=? AND octet=?',(device,octet)).rowcount!=1:
                raise Refused('Lease changed. Nothing released.')
    return ip


def configured_authority(text):
    # The packaged EnvironmentFile uses literal single-line values. Refuse ambiguous continuations or quotes.
    entries = [line.partition('=') for line in map(str.strip, text.split('\n')) if line and line[0] not in '#;']
    if any(not separator or key!=key.strip() or any(c in value for c in "\\\"'") for key,separator,value in entries):
        raise Refused('Use the packaged literal single-line environment format for lease maintenance.')
    def value(key):
        matches = [v.strip() for k,_,v in entries if k==key]
        if len(matches)!=1 or not matches[0]:
            raise Refused('Maintenance requires one explicit course name, network and issuer UUID.')
        return matches[0]
    return tuple(map(value, ('COURSE_NAME','ET_NETWORK_NAME','COURSE_ISSUER_INSTANCE_ID')))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('application',type=int)
    parser.add_argument('--release',metavar='EXPECTED_IP')
    parser.add_argument('--verified-disconnected',action='store_true')
    args = parser.parse_args()
    def run(*cmd):
        return subprocess.run(cmd,env={},stdin=subprocess.DEVNULL,stdout=subprocess.PIPE,
                              stderr=subprocess.DEVNULL,timeout=5,check=True,text=True).stdout
    if run('/usr/bin/systemctl','show','-p','LoadState','--value','course-classroom.service').strip()!='loaded' or \
            run('/usr/bin/systemctl','show','-p','ActiveState','--value','course-classroom.service').strip()!='inactive':
        raise Refused('Stop the packaged course-classroom service for maintenance first.')
    course, network, instance = configured_authority(Path('/etc/course-assistant/classroom.env').read_text())
    def rpc(*cmd):
        return json.loads(run('/usr/local/lib/course-assistant/easytier-cli','-p','127.0.0.1:18121','-i',instance,'-o','json',*cmd))
    ip = maintain(Path('/var/lib/course-classroom/classroom.sqlite3'),rpc,course,network,instance,args.application,
                  args.release,args.verified_disconnected)
    print(f'{args.application}: {ip} — '+('lease released; revocation and binding retained.' if args.release
                                          else 'check only; lease retained.'))


if __name__=='__main__':
    try: main()
    except Refused as exc: raise SystemExit(str(exc)) from None
    except (OSError,ValueError,TypeError,KeyError,sqlite3.Error,subprocess.SubprocessError):
        raise SystemExit('Cannot verify database, issuer or service state. No release confirmed; inspect before retry.') from None
