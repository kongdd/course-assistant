#!/bin/sh
# Used only by check-systemd-vm.py, inside its disposable NoCloud guest.
set -eu
# Refuse before any write (including diagnostic console output).
[ "$(cat /sys/class/dmi/id/product_name 2>/dev/null)" = 'Course QA disposable guest' ] || exit 2
[ "$(findmnt -n -o FSTYPE /mnt/courseqa)" = iso9660 ] || exit 2
umask 077
stage=install
report() {
    for unit in course-issuer course-classroom course-qa-https course-qa-proof; do
        props=$(systemctl show -p ActiveState -p Result -p ExecMainStatus --value "$unit" | tr '\n' ' ')
        printf 'COURSE-QA-UNIT %s %s\n' "$unit" "$props" > /dev/ttyS0
    done
    echo "COURSE-QA-FAIL $stage" > /dev/ttyS0
}
trap 'rc=$?; if [ "$rc" -ne 0 ]; then report; fi' EXIT
cd /mnt/courseqa
[ ! -e /etc/course-assistant ]
tar -xzf release.tgz -C /run
cd /run/linux-x64
sha256sum -c SHA256SUMS >/dev/null
dest=/usr/local/lib/course-assistant
install -d -m 0755 "$dest"
install -m 0755 classroom course-cli easytier-ip /mnt/courseqa/easytier-core /mnt/courseqa/easytier-cli /mnt/courseqa/caddy "$dest/"
install -m 0644 release-lease.py "$dest/"
# Run selected tests with official Linux EasyTier before the packaged units start.
qa=$(mktemp -d); chmod 0755 "$qa"; install -d -m 0755 "$qa/scripts"
install -m 0644 teacher-resource.toml student-ingress.toml "$qa/"
if [ -f /mnt/courseqa/kernel-tun.py ]; then
    stage=kernel-tun
    modprobe tun
    install -m 0644 scripts/check-withdrawal-path.py "$qa/"
    python3 /mnt/courseqa/kernel-tun.py "$qa/check-withdrawal-path.py" >/dev/ttyS0
else
stage=teacher-profile
install -m 0644 teacher-profile.py "$qa/"
install -m 0644 scripts/check-teacher-profile.py scripts/check-credentials.py "$qa/scripts/"
(cd / && runuser -u nobody -- env PATH="$dest:/usr/bin:/bin" python3 "$qa/scripts/check-teacher-profile.py") || { echo 'COURSE-QA-FAIL teacher profile' >/dev/ttyS0; exit 1; }
echo COURSE-QA-TEACHER-PROFILE >/dev/ttyS0
stage=agent-queue
install -m 0644 release-lease.py "$qa/"
install -m 0644 scripts/check-managed.py scripts/check-withdrawal-path.py "$qa/scripts/"
# Export only source line and exception type on failure, never arguments/locals or HTTP bodies.
(cd / && runuser -u nobody -- env PATH="$dest:/usr/bin:/bin" python3 - "$qa/scripts/check-managed.py" "$dest/classroom") >/dev/ttyS0 <<'PY'
from pathlib import Path
import runpy, sys, traceback
sys.argv.pop(0)
try:
    runpy.run_path(sys.argv[0], run_name='__main__')
except Exception as exc:
    frames = [f for f in traceback.extract_tb(exc.__traceback__) if Path(f.filename).name in ('check-managed.py','check-credentials.py')]
    where = ' '.join(f'{Path(f.filename).stem}:{f.lineno}' for f in frames)
    print('COURSE-QA-FAIL managed',type(exc).__name__,where,flush=True)
    sys.exit(1)
PY
echo COURSE-QA-AGENT-QUEUE >/dev/ttyS0
fi
rm -rf "$qa"
stage=install
install -m 0644 course-issuer.service course-classroom.service /etc/systemd/system/
sh init-managed-env.sh /etc/course-assistant
# Keep the generated issuer key inside the VM. Use the test-only classroom login.
sed -i '/^COURSE_TEACHER_TOKEN=/d; /^COURSE_CLASSROOM_URL=/d; /^COURSE_WEB_HOST=/d' /etc/course-assistant/classroom.env
cat /mnt/courseqa/web.env >>/etc/course-assistant/classroom.env
install -d -m 0700 /etc/course-qa
install -m 0600 /mnt/courseqa/Caddyfile /mnt/courseqa/leaf.pem /mnt/courseqa/leaf.key /etc/course-qa/
cat >/etc/systemd/system/course-qa-https.service <<'UNIT'
[Unit]
Description=Disposable test HTTPS proxy
After=course-classroom.service
[Service]
DynamicUser=yes
StateDirectory=course-qa-https
WorkingDirectory=/var/lib/course-qa-https
LoadCredential=Caddyfile:/etc/course-qa/Caddyfile
LoadCredential=leaf.pem:/etc/course-qa/leaf.pem
LoadCredential=leaf.key:/etc/course-qa/leaf.key
ExecStart=/usr/local/lib/course-assistant/caddy run --adapter caddyfile --config %d/Caddyfile
Environment=XDG_DATA_HOME=/var/lib/course-qa-https XDG_CONFIG_HOME=/var/lib/course-qa-https
NoNewPrivileges=yes
ProtectSystem=strict
[Install]
WantedBy=multi-user.target
UNIT
install -m 0755 /mnt/courseqa/boot-proof.sh /usr/local/lib/course-assistant/boot-proof
cat >/etc/systemd/system/course-qa-proof.service <<'UNIT'
[Unit]
After=course-qa-https.service course-classroom.service course-issuer.service
[Service]
Type=oneshot
ExecStart=/usr/local/lib/course-assistant/boot-proof
StandardOutput=journal+console
StandardError=journal+console
[Install]
WantedBy=multi-user.target
UNIT
stage=verify
systemctl daemon-reload
systemd-analyze verify /etc/systemd/system/course-issuer.service /etc/systemd/system/course-classroom.service
stage=enable
systemctl enable --now course-issuer course-classroom course-qa-https course-qa-proof
