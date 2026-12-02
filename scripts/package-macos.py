"""Build and inspect a script-free Apple Silicon lab installer. Does not install or request privileges."""
import argparse
import hashlib
from pathlib import Path
import shutil
import subprocess
import tempfile
from xml.etree import ElementTree

ROOT = Path(__file__).resolve().parents[1]
LOCATION = '/Library/PrivilegedHelperTools/course-assistant-student'
LAUNCH = 'Join Course.command'
UPSTREAM = {'easytier-core':'08824503bdea341015ce9dbfed3153c953ee933a595f217063fb7010f205cb77',
            'easytier-cli':'560340cb8bd9abf215fe681ec215ca062214ac50da27e2a9c4167813dc8e80ac'}


def run(*args):
    return subprocess.check_output(args,text=True).strip()


def package(join, et):
    dest=ROOT/'dist'; dest.mkdir(exist_ok=True)
    files={'join':join, **{n:et/n for n in ('easytier-core','easytier-cli')},
           LAUNCH:ROOT/'deploy/macos'/LAUNCH, 'student-ingress.toml':ROOT/'deploy/student-ingress.toml',
           'MACOS-TEST.md':ROOT/'deploy/macos/MACOS-TEST.md'}
    for name in ('EasyTier-LICENSE.txt','GPL-3.0.txt'):
        files[name]=ROOT/'deploy/windows'/name
    modes={n:0o755 if n in ('join','easytier-core','easytier-cli',LAUNCH) else 0o644 for n in files}
    with tempfile.TemporaryDirectory(dir=dest) as tmp:
        stage=Path(tmp)/'stage'; stage.mkdir(); stage.chmod(0o755)
        for name,source in files.items():
            path=stage/name; shutil.copyfile(source,path); path.chmod(modes[name])
            if name in UPSTREAM and hashlib.sha256(path.read_bytes()).hexdigest()!=UPSTREAM[name]:
                raise ValueError('not the pinned upstream binary: '+name)
            if name in ('join','easytier-core','easytier-cli'):
                if run('/usr/bin/lipo','-archs',path)!='arm64': raise ValueError('expected arm64: '+name)
                run('/usr/bin/codesign','--verify','--strict',path)
                deps=run('/usr/bin/otool','-L',path).splitlines()[1:]
                if not deps or not all(s.strip().startswith(('/usr/lib/','/System/Library/')) for s in deps):
                    raise ValueError('unexpected dynamic dependency: '+name)
        out=Path(tmp)/'macos-arm64-student-test.pkg'
        run('/usr/bin/pkgbuild','--root',stage,'--install-location',LOCATION,'--ownership','recommended',
            '--identifier','org.course-helper.student.pilot','--version','0.1.0',out)
        expanded=Path(tmp)/'expanded'; run('/usr/sbin/pkgutil','--expand-full',out,expanded)
        info=ElementTree.parse(expanded/'PackageInfo').getroot()
        if info.get('install-location')!=LOCATION or (expanded/'Scripts').exists() or info.find('scripts') is not None:
            raise ValueError('unexpected install location or install hooks')
        payload=expanded/'Payload'
        if {p.name for p in payload.iterdir()}!=set(files): raise ValueError('payload allowlist mismatch')
        for name,source in files.items():
            p=payload/name
            if p.is_symlink() or p.read_bytes()!=source.read_bytes(): raise ValueError('payload differs: '+name)
        entries={}
        for row in run('/usr/bin/lsbom','-p','fmug',expanded/'Bom').splitlines():
            name,mode,uid,gid=row.split('\t'); entries[name]=(int(mode,8),int(uid),int(gid))
        expected={'.':(0o40755,0,0), **{'./'+n:(0o100000|m,0,0) for n,m in modes.items()}}
        # pkgbuild may record a per-file AppleDouble metadata member in the BOM.
        for n in files:
            metadata=entries.pop('./._'+n,None)
            if metadata is not None and metadata!=expected['./'+n]: raise ValueError('unexpected metadata mode: '+n)
        if entries!=expected: raise ValueError('installer ownership or permissions mismatch')
        for name in ('easytier-core','easytier-cli'):
            if run(payload/name,'--version')!=name+' 2.7.1-0d9c52b1-20261115': raise ValueError('unexpected EasyTier version')
        final=out.replace(dest/out.name)
    final.with_suffix('.pkg.sha256').write_text(f'{hashlib.sha256(final.read_bytes()).hexdigest()}  {final.name}\n')
    print(final)


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('join',type=Path); parser.add_argument('easytier_release_dir',type=Path)
    args=parser.parse_args(); package(args.join,args.easytier_release_dir)
