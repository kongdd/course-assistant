"""Build and inspect an arm64 or x86_64 macOS lab installer without installing it."""
import argparse
import hashlib
from pathlib import Path
import platform
import plistlib
import shutil
import subprocess
import tempfile
from xml.etree import ElementTree

ROOT = Path(__file__).resolve().parents[1]
LOCATION = '/Library/PrivilegedHelperTools/course-assistant-student'
LAUNCH = 'Join Course.command'
UPSTREAM = {
    'arm64': {'easytier-core':'08824503bdea341015ce9dbfed3153c953ee933a595f217063fb7010f205cb77',
              'easytier-cli':'560340cb8bd9abf215fe681ec215ca062214ac50da27e2a9c4167813dc8e80ac'},
    'x86_64': {'easytier-core':'0ebc3972ffe8ab95962dc83907ad7db84d0761fb3109096663dfb399248c443f',
               'easytier-cli':'576e7f1dbb9151e64d2bf5b86b33129cbc90ac82aa37490030a95a20349757dd'},
}


def run(*args):
    return subprocess.check_output(args,text=True).strip()


def package(join, et):
    arch=run('/usr/bin/lipo','-archs',join)
    if arch not in UPSTREAM: raise ValueError('expected a single arm64 or x86_64 slice')
    pins=UPSTREAM[arch]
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
            if name=='join' or name in pins:
                if run('/usr/bin/lipo','-archs',path)!=arch: raise ValueError('architecture mismatch: '+name)
                if name in pins and hashlib.sha256(path.read_bytes()).hexdigest()!=pins[name]:
                    raise ValueError('not the pinned upstream binary: '+name)
                # Official Intel EasyTier is unsigned; keep its pinned upstream bytes unchanged.
                if arch=='arm64' or name=='join': run('/usr/bin/codesign','--verify','--strict',path)
                deps=run('/usr/bin/otool','-L',path).splitlines()[1:]
                if not deps or not all(s.strip().startswith(('/usr/lib/','/System/Library/')) for s in deps):
                    raise ValueError('unexpected dynamic dependency: '+name)
        work=Path(tmp); component=work/'student.pkg'
        run('/usr/bin/pkgbuild','--root',stage,'--install-location',LOCATION,'--ownership','recommended',
            '--identifier','org.course-helper.student.pilot','--version','0.1.0',component)
        requirements=work/'requirements.plist'; requirements.write_bytes(plistlib.dumps({'arch':[arch]}))
        out=work/f'macos-{arch}-student-test.pkg'
        run('/usr/bin/productbuild','--product',requirements,'--package',component,out)
        expanded=work/'expanded'; run('/usr/sbin/pkgutil','--expand-full',out,expanded)
        distribution=ElementTree.parse(expanded/'Distribution').getroot()
        if distribution.find('options').get('hostArchitectures')!=arch or distribution.find('script') is not None:
            raise ValueError('unexpected architecture or install script')
        component_dir=expanded/component.name
        info=ElementTree.parse(component_dir/'PackageInfo').getroot()
        if info.get('install-location')!=LOCATION or (component_dir/'Scripts').exists() or info.find('scripts') is not None:
            raise ValueError('unexpected install location or install hooks')
        payload=component_dir/'Payload'
        if {p.name for p in payload.iterdir()}!=set(files): raise ValueError('payload allowlist mismatch')
        for name,source in files.items():
            p=payload/name
            if p.is_symlink() or p.read_bytes()!=source.read_bytes(): raise ValueError('payload differs: '+name)
        entries={}
        for row in run('/usr/bin/lsbom','-p','fmug',component_dir/'Bom').splitlines():
            name,mode,uid,gid=row.split('\t'); entries[name]=(int(mode,8),int(uid),int(gid))
        expected={'.':(0o40755,0,0), **{'./'+n:(0o100000|m,0,0) for n,m in modes.items()}}
        # pkgbuild may record a per-file AppleDouble metadata member in the BOM.
        for n in files:
            metadata=entries.pop('./._'+n,None)
            if metadata is not None and metadata!=expected['./'+n]: raise ValueError('unexpected metadata mode: '+n)
        if entries!=expected: raise ValueError('installer ownership or permissions mismatch')
        if platform.machine()==arch:
            for name in pins:
                if run(payload/name,'--version')!=name+' 2.7.1-0d9c52b1-20261115': raise ValueError('unexpected EasyTier version')
        final=out.replace(dest/out.name)
    final.with_suffix('.pkg.sha256').write_text(f'{hashlib.sha256(final.read_bytes()).hexdigest()}  {final.name}\n')
    print(final)


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('join',type=Path); parser.add_argument('easytier_release_dir',type=Path)
    args=parser.parse_args(); package(args.join,args.easytier_release_dir)
