"""Package trusted AMD64 build outputs and pinned upstream Wintun. Requires llvm-readobj."""
import argparse
import hashlib
import io
import re
import subprocess
import sys
from pathlib import Path
from tempfile import TemporaryDirectory
from xml.etree import ElementTree
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

ROOT = Path(__file__).resolve().parents[1]
WINDOWS = ROOT/'deploy/windows'
WINTUN_ZIP = '07c256185d6ee3652e09fa55c0b673e2624b565e02c4b9091c79ca7d2f24ef51'
WINTUN_DLL = 'e5da8447dc2c320edc0fc52fa01885c103de8c118481f683643cacc3220dafce'
sha = lambda data: hashlib.sha256(data).hexdigest()
SYSTEM_DLLS = set('''advapi32 bcrypt bcryptprimitives cfgmgr32 combase comdlg32 crypt32 iphlpapi kernel32
    msvcrt nci ntdll ole32 oleaut32 rpcrt4 setupapi shell32 shlwapi ucrtbase user32 userenv version wintrust ws2_32
    api-ms-win-core-synch-l1-2-0 api-ms-win-devices-query-l1-1-0 api-ms-win-devices-swdevice-l1-1-0'''.split())
SYSTEM_DLLS.update('api-ms-win-crt-'+name+'-l1-1-0' for name in '''convert environment filesystem heap locale
    math private runtime stdio string time utility'''.split())


def inspect(path):
    report = subprocess.check_output(['llvm-readobj', '--file-headers', '--coff-imports', '--coff-resources', path],
                                     text=True, timeout=30)
    # Both ordinary and delayed imports are prerequisites; never trust a DLL search on the build host.
    headings = re.findall(r'(?m)^(?:Import|DelayImport) \{$',report)
    names = re.findall(r'(?im)^(?:Import|DelayImport) \{\n  Name: ([a-z0-9_.-]+)\.dll$',report)
    dlls = {n.lower() for n in names}
    if 'Machine: IMAGE_FILE_MACHINE_AMD64' not in report or len(headings)!=len(names) or 'kernel32' not in dlls:
        sys.exit('Missing AMD64 PE or import evidence: '+path.name)
    unexpected = dlls - SYSTEM_DLLS - {'wintun'}
    if unexpected:
        sys.exit(f'Unexpected or unbundled DLL import in {path.name}: '+', '.join(n+'.dll' for n in sorted(unexpected)))
    if path.name!='join.exe': return dlls
    section = re.findall(r'(?ms)^  Type: MANIFEST \(ID 24\) \[\n(.*?)(?=^  \])',report)
    xml = b''
    if len(section)==1 and re.findall(r'Name: \(ID (\d+)\)',section[0])==['1'] and section[0].count('Data (')==1:
        xml = bytes.fromhex(' '.join(re.findall(r'(?m)^\s+[0-9A-Fa-f]+: ([0-9A-Fa-f ]+)\s+\|',section[0])))
    try:
        levels = ElementTree.fromstring(xml.rstrip(b'\0')).findall('.//{*}requestedExecutionLevel')
    except ElementTree.ParseError:
        levels = []
    if len(levels)!=1 or levels[0].attrib!={'level':'asInvoker','uiAccess':'false'} or 'Symbol: ShellExecuteExW ' not in report:
        sys.exit('Expected an asInvoker manifest and explicit OS elevation in join.exe')
    return dlls


def package(course, easytier, wintun, dist):
    sources = {n:course/n for n in ('join.exe','course-cli.exe')}
    sources.update({n:easytier/n for n in ('easytier-core.exe','easytier-cli.exe')})
    sources.update({n:WINDOWS/n for n in ('EasyTier-LICENSE.txt','GPL-3.0.txt','easytier-v2.7.1.patch','WINDOWS-BUILD.md')})
    sources.update({n:ROOT/n for n in ('CLI.md','ACCEPTANCE.md','course.example.json','scripts/check-windows.ps1',
                                      'scripts/check-windows-withdrawal.ps1','scripts/WINDOWS-TEST.md','scripts/RUSTDESK-TEST.md')})
    sources.update({'教师说明.md':ROOT/'README.md','student-ingress.toml':ROOT/'deploy/student-ingress.toml'})
    upstream = wintun.read_bytes()
    if sha(upstream)!=WINTUN_ZIP: sys.exit('Expected the original Wintun 0.14.1 ZIP')
    with ZipFile(io.BytesIO(upstream)) as z:
        dll, license_text = (z.read(n) for n in ('wintun/bin/amd64/wintun.dll','wintun/LICENSE.txt'))
    if sha(dll)!=WINTUN_DLL or license_text!=(WINDOWS/'Wintun-LICENSE.txt').read_bytes():
        sys.exit('Wintun binary or license differs from pinned source')
    members = {n:p.read_bytes() for n,p in sources.items()}
    members.update({'wintun.dll':dll,'Wintun-LICENSE.txt':license_text})
    dist.mkdir(parents=True,exist_ok=True)
    with TemporaryDirectory(dir=dist) as tmp:
        stage = Path(tmp)
        imports = []
        for name,data in sorted(members.items()):
            if name.endswith(('.exe','.dll')):
                image = stage/name; image.write_bytes(data)
                imports.append(name+': '+', '.join(dll+'.dll' for dll in sorted(inspect(image))))
        members['PE-IMPORTS.txt'] = ('\n'.join(imports)+'\n').encode()
        members['SHA256SUMS'] = ''.join(f'{sha(data)}  {name}\n' for name,data in sorted(members.items())).encode()
        archive = stage/'windows-x64-test.zip'
        with ZipFile(archive,'w') as z:
            for name,data in sorted(members.items()):
                entry = ZipInfo('windows-x64/'+name)
                entry.create_system = 3
                entry.external_attr = 0o100644 << 16
                z.writestr(entry,data,compress_type=ZIP_DEFLATED)
        with ZipFile(archive) as z:
            if z.testzip() or {n.removeprefix('windows-x64/'):z.read(n) for n in z.namelist()}!=members:
                sys.exit('ZIP readback mismatch')
        digest = sha(archive.read_bytes())
        archive.replace(dist/archive.name)
        (dist/(archive.name+'.sha256')).write_text(f'{digest}  {archive.name}\n')
    print(dist/archive.name)


if __name__=='__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('course_release_dir',type=Path,help='directory with join.exe and course-cli.exe')
    parser.add_argument('easytier_release_dir',type=Path,help='directory with course EasyTier core and CLI binaries')
    parser.add_argument('wintun_zip',type=Path,help='official wintun-0.14.1.zip')
    parser.add_argument('--output-dir',type=Path,default=ROOT/'dist')
    args = parser.parse_args()
    package(args.course_release_dir,args.easytier_release_dir,args.wintun_zip,args.output_dir)
