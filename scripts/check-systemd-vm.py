"""Cold-boot a disposable Debian 12 VM before approval, after activation and after withdrawal. Never mount a host directory in the guest.
Usage: python3 scripts/check-systemd-vm.py debian.qcow2 easytier.zip caddy.tar.gz [--first-boot | --kernel-tun]
Requires QEMU x86_64, bsdtar (ISO9660 writer), OpenSSL, and the packaged Linux release.
"""
import argparse
from contextlib import closing, contextmanager
import hashlib
from http.client import HTTPSConnection
import json
import os
from pathlib import Path
import re
import runpy
import secrets
import shutil
import socket
import ssl
import subprocess
import sys
import tarfile
import tempfile
import time
import uuid
import zipfile

ROOT = Path(__file__).resolve().parents[1]
CERTS = runpy.run_path(str(ROOT/'scripts/check-https.py'))['certificates']


def verified(path, algorithm, expected):
    with path.open('rb') as f:
        if hashlib.file_digest(f, algorithm).hexdigest() != expected:
            raise ValueError(f'unrecognized QA artifact: {path.name}')


def seed(root, et, caddy, port, token, kernel_tun=False):
    media=root/'media'; media.mkdir()
    CERTS(root)
    for name in ('leaf.pem','leaf.key'): shutil.copyfile(root/name, media/name)
    shutil.copyfile(ROOT/'dist/linux-x64-test.tar.gz',media/'release.tgz')
    with zipfile.ZipFile(et) as archive:
        for name in ('easytier-core','easytier-cli'):
            (media/name).write_bytes(archive.read('easytier-linux-x86_64/'+name))
    with tarfile.open(caddy) as archive:
        file=next(m for m in archive if m.isfile() and m.name.lstrip('./')=='caddy')
        with (media/'caddy').open('wb') as out: shutil.copyfileobj(archive.extractfile(file),out)
    origin=f'https://localhost:{port}'
    template=(ROOT/'deploy/Caddyfile.managed.example').read_text()
    site=template.replace('classroom.example.com {',origin+' {\n    tls {$CREDENTIALS_DIRECTORY}/leaf.pem {$CREDENTIALS_DIRECTORY}/leaf.key')
    (media/'Caddyfile').write_text('{\n admin off\n auto_https off\n skip_install_trust\n}\n'+site)
    (media/'web.env').write_text(f'COURSE_TEACHER_TOKEN={token}\nCOURSE_CLASSROOM_URL={origin}\nCOURSE_WEB_HOST=localhost:{port}\n')
    shutil.copyfile(ROOT/'scripts/vm-install.sh',media/'install.sh')
    if kernel_tun: shutil.copyfile(ROOT/'scripts/vm-kernel-tun.py',media/'kernel-tun.py')
    (media/'boot-proof.sh').write_text('''#!/bin/sh
set -eu
for unit in course-classroom course-issuer course-qa-https; do
    systemctl is-enabled --quiet "$unit"; systemctl is-active --quiet "$unit"
done
for port in 18119 18121 18122; do
    n=0
    until [ "$(ss -H -lnt "sport = :$port" | awk '{sub(/%lo:/, ":", $4); print $4}')" = "127.0.0.1:$port" ]; do
        n=$((n+1)); [ "$n" -lt 80 ] || { ss -H -lnt | awk '{print "COURSE-QA-LISTEN " $4}'; echo "COURSE-QA-FAIL listener $port"; exit 1; }; sleep .25
    done
done
a=$(awk '/^Uid:/ {print $2}' /proc/$(systemctl show -p MainPID --value course-classroom)/status)
b=$(awk '/^Uid:/ {print $2}' /proc/$(systemctl show -p MainPID --value course-issuer)/status)
[ "$a" -gt 0 ] && [ "$b" -gt 0 ] && [ "$a" != "$b" ] || exit 1
# Count grants on the configured instance after each cold boot. No IDs or secrets go to the host.
issuer_id=$(python3 -c 'import tomllib; print(tomllib.load(open("/etc/course-assistant/issuer-instance.toml","rb"))["instance_id"])')
keys=$(/usr/local/lib/course-assistant/easytier-cli -p 127.0.0.1:18121 -i "$issuer_id" -o json credential list)
count=$(printf '%s' "$keys" | python3 -c 'import json,sys; d=json.load(sys.stdin); assert isinstance(d,dict); rows=d["credentials"] if d else []; assert isinstance(rows,list); print(len(rows))')
inspect() { runuser -u nobody -- /usr/local/lib/course-assistant/easytier-ip --managed-local; }
modprobe qemu_fw_cfg
if [ -f /sys/firmware/qemu_fw_cfg/by_name/opt/course/student/raw ]; then
    # Boot 2 only: use the synthetic student's issued credential, never the issuer secret.
    cfg=/sys/firmware/qemu_fw_cfg/by_name/opt/course/student/raw
    state=$(mktemp -d); core=/usr/local/lib/course-assistant/easytier-core
    # The destination is on lo, not the guest's egress NIC. Use normal routing in this no-TUN fixture.
    ET_NETWORK_NAME=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["network_name"])' "$cfg")
    ET_CREDENTIAL=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["credential"])' "$cfg")
    export ET_NETWORK_NAME ET_CREDENTIAL
    "$core" --state-dir "$state" --machine-id a4b-student --hostname a4b-student --bind-device false --secure-mode --private-mode --no-tun --no-listener --disable-ipv6 --disable-upnp --disable-p2p --stun-servers --tcp-stun-servers --disable-udp-hole-punching --disable-tcp-hole-punching -i 10.144.77.3/24 -p tcp://127.0.0.1:18122 -r 127.0.0.1:18132 >/dev/null 2>&1 &
    pid=$!; unset ET_CREDENTIAL ET_NETWORK_NAME
    trap 'kill "$pid" 2>/dev/null || true; wait "$pid" || true; rm -rf "$state"' EXIT
    n=0; until inspect | grep -Fq '10.144.77.3   a4b-student（在线）'; do
        n=$((n+1)); if [ "$n" -ge 25 ]; then
            rows=$(/usr/local/lib/course-assistant/easytier-cli -p 127.0.0.1:18121 -o json peer | python3 -c 'import json,sys; print(len(json.load(sys.stdin)))')
            alive=no; if kill -0 "$pid" 2>/dev/null; then alive=yes; fi
            if inspect >/dev/null 2>&1; then readable=yes; else readable=no; fi
            echo "COURSE-QA-FAIL operator online rows $rows alive $alive readable $readable"; exit 1
        fi; sleep 1
    done
    kill "$pid"; wait "$pid" || true; trap - EXIT; rm -rf "$state"
    n=0; until inspect | grep -Fq '10.144.77.3   已租用（当前未见在线）'; do n=$((n+1)); [ "$n" -lt 25 ] || { echo 'COURSE-QA-FAIL operator offline'; exit 1; }; sleep 1; done
fi
view=$(inspect) || { echo 'COURSE-QA-FAIL operator snapshot'; exit 1; }
if printf '%s' "$view" | grep -Fq '10.144.77.3   已租用（当前未见在线）'; then next=4; else next=3; fi
maintenance=/sys/firmware/qemu_fw_cfg/by_name/opt/course/release-test/raw
if [ -f "$maintenance" ]; then
    next=5 # Both .3 (revoked) and .4 (approved) were retained across boot 4.
    if python3 /usr/local/lib/course-assistant/release-lease.py 1 --release 10.144.77.3 --verified-disconnected; then
        echo 'COURSE-QA-FAIL released with classroom active'; exit 1
    fi
fi
printf '%s' "$view" | grep -Fq "最小候选：10.144.77.$next" || { echo 'COURSE-QA-FAIL candidate'; exit 1; }
if [ ! -e /etc/course-qa/checked-issuer-alias ]; then
    # Disposable guest only: a healthy but wrong instance at the same local endpoint.
    (
        state=$(mktemp -d)
        core=/usr/local/lib/course-assistant/easytier-core
        cli=/usr/local/lib/course-assistant/easytier-cli
        name=$(awk -F= '$1=="ET_NETWORK_NAME" {print $2}' /etc/course-assistant/issuer.env)
        systemctl stop course-issuer || exit 1
        restore() {
            if [ -n "${child:-}" ]; then kill "$child" 2>/dev/null || true; wait "$child" || true; fi
            rm -rf "$state"; systemctl start course-issuer
        }
        trap restore EXIT
        ET_NETWORK_NAME="$name" ET_NETWORK_SECRET="$(openssl rand -hex 32)" "$core" --instance-name "$name" \\
            --hostname course-issuer --ipv4 10.144.77.2/24 --no-tun --no-listener --secure-mode --private-mode \\
            --disable-ipv6 --disable-upnp --stun-servers --tcp-stun-servers --state-dir "$state" \\
            --rpc-portal 127.0.0.1:18121 >/dev/null 2>&1 &
        child=$!
        n=0; until timeout 4 "$cli" -p 127.0.0.1:18121 -o json peer | grep -Fq '10.144.77.2'; do
            n=$((n+1)); [ "$n" -lt 15 ] || exit 1; sleep .5
        done
        if wrong=$(inspect 2>&1); then exit 1; fi
        printf '%s' "$wrong" | grep -Fq '签发器不可用，剩余数量未知' || exit 1
        if printf '%s' "$wrong" | grep -Eq '最小候选|查询时可用|未核实签发器 UUID'; then exit 1; fi
    ) || { echo 'COURSE-QA-FAIL operator wrong issuer'; exit 1; }
    n=0; until inspect | grep -Fq "最小候选：10.144.77.$next"; do
        n=$((n+1)); [ "$n" -lt 20 ] || { echo 'COURSE-QA-FAIL issuer restart'; exit 1; }; sleep .5
    done
    touch /etc/course-qa/checked-issuer-alias
    echo COURSE-QA-ISSUER-ALIAS
fi
# Fault injection ONLY in this disposable guest: keep the issuer visibly online without the lease authority.
systemctl stop course-classroom
if missing=$(inspect 2>&1); then echo 'COURSE-QA-FAIL accepted missing leases'; exit 1; fi
printf '%s' "$missing" | grep -Fq '剩余数量未知' && printf '%s' "$missing" | grep -Fq 'course-issuer' || { echo 'COURSE-QA-FAIL missing diagnostics'; exit 1; }
if printf '%s' "$missing" | grep -Eq '最小候选|查询时可用'; then echo 'COURSE-QA-FAIL guessed free address'; exit 1; fi
if [ -f "$maintenance" ]; then
    # Explicit synthetic maintenance case only; normal boots never release anything.
    release() { python3 /usr/local/lib/course-assistant/release-lease.py "$@"; }
    # Check the shipped maintenance command with a wrong EnvironmentFile course, then restore it.
    (
        conf=/etc/course-assistant/classroom.env
        backup=$(mktemp /etc/course-assistant/qa-env.XXXXXX) || exit 1
        cp -- "$conf" "$backup" || { rm -f -- "$backup"; exit 1; }
        trap 'mv -- "$backup" "$conf"' EXIT
        sed -i 's/^COURSE_NAME=pilot$/COURSE_NAME=wrong-fixture-course/' "$conf" || exit 1
        if rejected=$(release 1 --release 10.144.77.3 --verified-disconnected 2>&1); then exit 1; fi
        printf '%s' "$rejected" | grep -Fq 'does not match a single-course classroom database'
    ) || { echo 'COURSE-QA-FAIL wrong maintenance course'; exit 1; }
    echo COURSE-QA-MAINTENANCE-COURSE
    release 1 | grep -Fq 'check only; lease retained' || { echo 'COURSE-QA-FAIL release preview'; exit 1; }
    release 1 --release 10.144.77.3 --verified-disconnected | grep -Fq 'lease released' || { echo 'COURSE-QA-FAIL confirmed release'; exit 1; }
    next=3
fi
systemctl start course-classroom
# Type=simple starts the process before it has opened the DB and HTTP listener.
n=0; until inspect | grep -Fq "最小候选：10.144.77.$next"; do
    n=$((n+1)); [ "$n" -lt 20 ] || { echo 'COURSE-QA-FAIL lease authority restart'; exit 1; }; sleep .5
done
printf 'COURSE-QA-BOOT %s %s %s grants=%s next=%s\\n' "$(cat /proc/sys/kernel/random/boot_id)" "$a" "$b" "$count" "$next"
''')
    (media/'meta-data').write_text('instance-id: course-qa\nlocal-hostname: course-qa\n')
    (media/'network-config').write_text('version: 2\nethernets:\n  vmnic:\n    match: {macaddress: "52:54:00:42:42:42"}\n    dhcp4: true\n')
    cmds=['mkdir -p /mnt/courseqa','mount -o ro /dev/vdb /mnt/courseqa','sh /mnt/courseqa/install.sh']
    (media/'user-data').write_text('#cloud-config\n'+json.dumps({'ssh_pwauth':False,'runcmd':[['sh','-ec',' && '.join(cmds)]]}))
    iso=root/'qa.iso'
    subprocess.run(['bsdtar','--format=iso9660','--options','iso9660:volume-id=cidata','-cf',iso,'-C',media,'.'],check=True)
    return iso


@contextmanager
def machine(root, disk, iso, port, number, student=None, kernel_tun=False):
    qmp=root/'qmp'; qmp.unlink(missing_ok=True)
    log=root/f'boot{number}.log'
    cmd=[os.getenv('QEMU','qemu-system-x86_64'),'-machine','pc,accel=tcg','-cpu','max','-m','1024','-smp','2',
         '-smbios','type=1,product=Course QA disposable guest','-drive',f'file={disk},format=qcow2,if=virtio',
         '-drive',f'file={iso},format=raw,if=virtio,readonly=on','-netdev',f'user,id=n,restrict=on,ipv6=off,hostfwd=tcp:127.0.0.1:{port}-:{port}',
         '-device','virtio-net-pci,netdev=n,mac=52:54:00:42:42:42','-display','none','-monitor','none',
         '-qmp',f'unix:{qmp},server=on,wait=off','-serial','stdio','-no-reboot']
    if number==4: cmd+=['-fw_cfg','name=opt/course/release-test,string=yes']
    if student is not None:
        config=root/'student-fw.json'; config.touch(mode=0o600,exist_ok=False)
        config.write_text(json.dumps({k:student[k] for k in ('network_name','credential')}))
        cmd+=['-fw_cfg',f'name=opt/course/student,file={config}']
    if os.getenv('QEMU_FIRMWARE'): cmd+=['-L',os.environ['QEMU_FIRMWARE']]
    with log.open('wb') as output,subprocess.Popen(cmd,stdin=subprocess.DEVNULL,stdout=output,stderr=output) as p:
        try:
            end=time.monotonic()+(480 if number==1 else 210)
            while time.monotonic()<end:
                found=re.search(rb'COURSE-QA-BOOT ([0-9a-f-]{36}) (\d+) (\d+) grants=(\d+) next=(\d+)',log.read_bytes())
                if found: break
                failures=re.findall(rb'COURSE-QA-FAIL [A-Za-z0-9 .:-]+',log.read_bytes())
                if failures and not failures[-1].startswith(b'COURSE-QA-FAIL listener'):
                    units=re.findall(rb'COURSE-QA-(?:UNIT [a-z0-9 -]+|LISTEN [a-z0-9%.*:\[\]]+)',log.read_bytes())
                    timings=re.findall(rb'COURSE-QA-DIAG [a-z]+ status -?\d+ ms \d+ bytes \d+',log.read_bytes())
                    raise RuntimeError(b'; '.join(units+timings+failures).decode())
                if p.poll() is not None:
                    errors=[s for s in log.read_text(errors='replace').splitlines() if s.startswith(('qemu-system-x86_64:','dyld['))]
                    raise RuntimeError(f'VM exited before service verification ({p.returncode}): '+ '; '.join(errors[-2:]))
                time.sleep(1)
            else: raise RuntimeError('timeout waiting for systemd, distinct UIDs and private listeners')
            if kernel_tun:
                assert b'COURSE-QA-KERNEL-TUN' in log.read_bytes(), 'missing actual kernel TUN test'
                print('PASS guest: classroom approval and withdrawal over real TUN; existing, fresh and stale-credential access denied; control unaffected',flush=True)
            if number==1 and not kernel_tun:
                assert b'COURSE-QA-AGENT-QUEUE' in log.read_bytes(), 'missing packaged Linux agent queue test'
                print('PASS guest: packaged course-cli preserves the second student ticket across finish, stale requests and revoke',flush=True)
                assert b'PASS: field probe observed loss of the original and fresh TCP path' in log.read_bytes(), 'missing packaged withdrawal probe'
                print('PASS guest: packaged withdrawal probe observed loss of both original and fresh TCP after relay withdrawal',flush=True)
                assert b'COURSE-QA-TEACHER-PROFILE' in log.read_bytes(), 'missing packaged teacher profile test'
                print('PASS guest: teacher profile issue, resource access, revoke and replacement with official Linux binaries',flush=True)
            if number==4:
                assert b'COURSE-QA-MAINTENANCE-COURSE' in log.read_bytes(), 'missing maintenance course refusal'
                print('PASS guest: packaged lease tool refused changed course settings before verified release',flush=True)
            if number==1:
                assert b'COURSE-QA-ISSUER-ALIAS' in log.read_bytes(), 'missing operator wrong-issuer refusal'
                print('PASS guest: read-only operator refuses a same-name issuer with the wrong UUID, then recovers',flush=True)
            boot=found.group(1).decode(); count=int(found.group(4))
            assert count==(1 if number in (2,4) else 0), 'issuer grant count did not survive cold boot'
            next_ip=int(found.group(5)); assert next_ip==(3 if number in (1,4) else 4), 'offline lease incorrectly reported as free'
            print(f'PASS boot {number}: enabled units, private listeners, {count} grants; operator candidate .{next_ip}, no candidate without leases',flush=True)
            yield boot
            with socket.socket(socket.AF_UNIX,socket.SOCK_STREAM) as client:
                client.settimeout(8);client.connect(str(qmp))
                with client.makefile('rwb',buffering=0) as control:
                    assert 'QMP' in json.loads(control.readline())
                    for op in ('qmp_capabilities','system_powerdown'):
                        control.write(json.dumps({'execute':op}).encode()+b'\n')
                        while True:
                            msg=json.loads(control.readline())
                            if 'error' in msg:raise RuntimeError('QMP refused '+op)
                            if 'return' in msg:break
            if p.wait(timeout=50)!=0:raise RuntimeError('VM shutdown failed')
        finally:
            if p.poll() is None:
                p.terminate()
                try:p.wait(timeout=5)
                except subprocess.TimeoutExpired:p.kill()


def check(base,et,caddy,first_boot_only=False,kernel_tun=False):
    verified(base,'sha512','2fc43c1c977c4e1d81aef0789b410e3d2b663aec32bc6b9340e102669b822311608aa93aa5fb9d98b585902134fb850a09e5aeaadfaf43be271d462b938c9397')
    verified(et,'sha256','8dc4f8576c7a4978c1f000630014b75ec88d172f6cb10935e72092ddd5ec7a9a')
    verified(caddy,'sha256','5b8cb7faf8726a2028ad96a66e54e6e81e8f361bc6175e5d22bbd997cc5177fb')
    with tempfile.TemporaryDirectory(prefix='course-vm-',dir='/tmp') as tmp:
        root=Path(tmp); disk=root/'guest.qcow2'; shutil.copyfile(base,disk)
        with socket.socket() as s:s.bind(('127.0.0.1',0));port=s.getsockname()[1]
        teacher=secrets.token_hex(32); iso=seed(root,et,caddy,port,teacher,kernel_tun)
        context=ssl.create_default_context(cafile=str(root/'ca.pem'))
        def http(path,data=None,token=None,expected=200):
            with closing(HTTPSConnection('localhost',port,context=context,timeout=10)) as conn:
                h={'Content-Type':'application/json'}
                if token:h['Authorization']='Bearer '+token
                conn.request('GET' if data is None else 'POST',path,None if data is None else json.dumps(data),h)
                resp=conn.getresponse()
                if resp.status!=expected:raise RuntimeError(f'{path}: expected {expected}, got {resp.status}')
                return resp.read()
        def call(path,*args):return json.loads(http('/api/'+path,*args))
        device={'device_id':str(uuid.uuid4()),'device_key':str(uuid.uuid4())}
        with machine(root,disk,iso,port,1,kernel_tun=kernel_tun) as first:
            assert call('course')=={'course':'pilot','managed':True}
            assert http('/app.js')==(ROOT/'web/app.js').read_bytes(), 'packaged browser code differs from tested code'
            preflight=root/'preflight.py'
            with tarfile.open(root/'media/release.tgz') as archive:
                preflight.write_bytes(archive.extractfile('linux-x64/scripts/check-classroom-origin.py').read())
            result=subprocess.run([sys.executable,preflight,f'https://localhost:{port}','--ca',root/'ca.pem','--course','pilot'],
                capture_output=True,timeout=35)
            if result.returncode or result.stderr:
                raise RuntimeError('packaged HTTPS preflight failed on the host')
            assert [row['status'] for row in json.loads(result.stdout)['checks']]==[200,401,401,404,404,404]
            print('PASS host to guest: packaged HTTPS preflight verified TLS, teacher auth and private routes',flush=True)
            receipt=call('apply',{'course':'pilot','name':'Demo','class_name':'A','student_no':'1'},None,201)['receipt']
            http('/api/bundle',{},receipt,403);call('review',{'ids':[1],'decision':'approved','class_name':'A'},teacher)
            bundle=call('bundle',{},receipt);assert bundle['api']==f'https://localhost:{port}'
            old=call('activate',device,bundle['activation']);assert old['ip']=='10.144.77.3' and old['credential']
            ticket=call('raise',{},receipt)['ticket']
            assert ticket and call('status',None,receipt)=={'status':'approved','ticket':ticket}
            row,=call('queue',None,teacher)['rows']
            assert row['ticket']==ticket and 'connect_uri' not in row
            print('PASS external HTTPS: protected endpoints, approval, bound lease, issued credential and open student ticket',flush=True)
        if first_boot_only or kernel_tun: return
        with machine(root,disk,iso,port,2,old) as second:
            print('PASS A4b: real student .3 appeared online, exited, then remained leased; .4 was next',flush=True)
            assert first!=second and call('status',None,receipt)=={'status':'approved','ticket':ticket}
            call('finish',{'ticket':ticket},teacher)
            assert call('status',None,receipt)=={'status':'approved','ticket':None}
            assert call('activate',device,bundle['activation'])==old
            call('revoke',{'id':1},teacher);http('/api/activate',device,bundle['activation'],403)
            print('PASS OS cold boot: persisted decision, device, lease and credential; revoked activation denied',flush=True)
        with machine(root,disk,iso,port,3) as third:
            assert len({first,second,third})==3 and call('status',None,receipt)=={'status':'revoked','ticket':None}
            http('/api/bundle',{},receipt,403);http('/api/activate',device,bundle['activation'],403)
            new=call('apply',{'course':'pilot','name':'Control','class_name':'A','student_no':'2'},None,201)['receipt']
            call('review',{'ids':[2],'decision':'approved','class_name':'A'},teacher)
            other=call('bundle',{},new)['activation']
            second_device={'device_id':str(uuid.uuid4()),'device_key':str(uuid.uuid4())}
            lease=call('activate',second_device,other)
            assert lease['ip']=='10.144.77.4' and lease['credential']!=old['credential']
            print('PASS post-withdrawal cold boot: old activation denied, old issuer grant absent, new student received .4',flush=True)
        with machine(root,disk,iso,port,4) as fourth:
            assert len({first,second,third,fourth})==4
            http('/api/activate',device,bundle['activation'],403); http('/api/bundle',{},receipt,403)
            assert call('activate',second_device,other)==lease
            fresh=call('apply',{'course':'pilot','name':'Release test','class_name':'A','student_no':'3'},None,201)['receipt']
            call('review',{'ids':[3],'decision':'approved'},teacher)
            token=call('bundle',{},fresh)['activation']; http('/api/activate',device,token,403)
            replacement=call('activate',{'device_id':str(uuid.uuid4()),'device_key':str(uuid.uuid4())},token)
            assert replacement['ip']=='10.144.77.3' and replacement['credential']!=old['credential']
            print('PASS explicit local release: old activation and device denied, .4 unchanged, new device gets .3',flush=True)

if __name__=='__main__':
    if not __debug__: sys.exit('assertions required')
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('images',type=Path,nargs=3,metavar='IMAGE')
    mode=parser.add_mutually_exclusive_group()
    mode.add_argument('--first-boot',action='store_true',help='check packaging and HTTPS without the cold-restart gates')
    mode.add_argument('--kernel-tun',action='store_true',help='one boot; replace no-TUN fixtures with isolated guest kernel TUN test')
    args=parser.parse_args()
    check(*(p.resolve() for p in args.images),first_boot_only=args.first_boot,kernel_tun=args.kernel_tun)
