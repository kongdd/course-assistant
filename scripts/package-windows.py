"""Make the credential-free teacher test ZIP from an explicit allowlist. Requires llvm-readobj."""
import hashlib
import re
import subprocess
import sys
from pathlib import Path
from tempfile import TemporaryDirectory
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

root = Path(__file__).resolve().parents[1]
dist = root / 'dist'
stage = dist / 'windows-x64'
files = ('join.exe easytier-core.exe easytier-cli.exe wintun.dll course-cli.exe CLI.md EasyTier-LICENSE.txt '
         'GPL-3.0.txt Wintun-LICENSE.txt easytier-v2.7.1.patch WINDOWS-BUILD.md 教师说明.md '
         'course.example.json student-ingress.toml ACCEPTANCE.md scripts/check-windows.ps1 scripts/WINDOWS-TEST.md '
         'scripts/RUSTDESK-TEST.md').split()
sha = lambda data: hashlib.sha256(data).hexdigest()


def package():
    members = {name: (stage / name).read_bytes() for name in files}
    if members['student-ingress.toml'] != (root/'deploy/student-ingress.toml').read_bytes():
        sys.exit('Student policy differs from source')
    if sha(members['wintun.dll']) != 'e5da8447dc2c320edc0fc52fa01885c103de8c118481f683643cacc3220dafce':
        sys.exit('Unexpected Wintun: use unmodified official 0.14.1 amd64')
    for name in files[:5]:
        report = subprocess.check_output(['llvm-readobj', '--file-headers', '--coff-imports', stage/name], text=True)
        if 'Machine: IMAGE_FILE_MACHINE_AMD64' not in report or not re.search(r'(?im)^  Name: kernel32\.dll$', report):
            sys.exit('Missing AMD64 PE or import evidence: ' + name)
        if re.search(r'(?i)\b(packet|wpcap|windivert)(64)?\.(dll|sys)\b', report):
            sys.exit('Unexpected capture dependency: ' + name)
    members['SHA256SUMS'] = ''.join(f'{sha(data)}  {name}\n' for name, data in members.items()).encode()
    with TemporaryDirectory(dir=dist) as tmp:
        archive = Path(tmp) / 'windows-x64-test.zip'
        with ZipFile(archive, 'w') as z:
            for name, data in members.items():
                entry = ZipInfo('windows-x64/' + name)
                entry.create_system = 3
                entry.external_attr = 0o100644 << 16
                z.writestr(entry, data, compress_type=ZIP_DEFLATED)
        with ZipFile(archive) as z:
            if z.testzip() or {n.removeprefix('windows-x64/'): z.read(n) for n in z.namelist()} != members:
                sys.exit('ZIP readback mismatch')
        digest = sha(archive.read_bytes())
        archive.replace(dist / archive.name)
        (dist / (archive.name + '.sha256')).write_text(f'{digest}  {archive.name}\n')
    return digest


if __name__ == '__main__':
    print(package())
