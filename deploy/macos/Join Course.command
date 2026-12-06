#!/bin/sh
# Finder entry point for one dedicated lab Mac. No commands or arguments from the activation file.
set -eu
umask 077
export LC_ALL=C PATH=/usr/bin:/bin:/usr/sbin:/sbin
dir='/Library/PrivilegedHelperTools/course-assistant-student'
entry="$dir/Join Course.command"
stop() { printf '%s\n' "$1" >&2; exit 1; }
[ "$0" = "$entry" ] && [ "$#" = 0 ] || stop '请双击教师预装的课程启动器；不从下载目录启动。'
cd /
# The installer and admin provision these paths; never elevate a student-writable file.
trusted() {
    [ ! -L "$1" ] || return 1
    meta=$(/usr/bin/stat -f '%u %Lp' "$1") || return 1
    acl=$(/bin/ls -lde "$1") || return 1
    case "$acl" in *' allow '*) return 1 ;; esac
    set -- $meta
    [ "$1" = 0 ] && [ $((0$2 & 022)) -eq 0 ]
}
for d in /Library /Library/PrivilegedHelperTools "$dir"; do
    [ -d "$d" ] && trusted "$d" || stop '安装目录权限不符，请联系教师。'
done
for f in 'Join Course.command' join easytier-core easytier-cli student-ingress.toml activation.course; do
    [ -f "$dir/$f" ] && trusted "$dir/$f" || stop '课程组件、激活文件缺失或权限不符，请联系教师。'
done
[ "$(/usr/bin/stat -f %Lp "$dir/activation.course")" = 600 ] || stop '个人激活文件应由管理员私密保管。'
if [ -e "$dir/course-ca.pem" ] || [ -L "$dir/course-ca.pem" ]; then
    [ -f "$dir/course-ca.pem" ] && trusted "$dir/course-ca.pem" || stop '课程证书权限不符，请联系教师。'
fi
if [ "$(/usr/bin/id -u)" != 0 ]; then
    printf '%s\n' '课程网卡需要系统管理员授权；可按 Ctrl+C 取消。无管理员权限请联系教师。'
    exec /usr/bin/sudo -H -- "$entry"
fi
home=/var/root/.course-assistant-home
/bin/mkdir -p -m 0700 "$home"
trusted "$home" && [ "$(/usr/bin/stat -f %Lp "$home")" = 700 ] || stop '课程状态目录权限不符。'
exec /usr/bin/env -i COURSE_MANAGED_ONLY=1 HOME="$home" PATH="$PATH" "$dir/join"
