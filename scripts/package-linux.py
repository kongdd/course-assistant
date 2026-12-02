"""Package classroom and easytier-ip from the same Linux x86_64 release directory."""
import gzip
import hashlib
import io
from pathlib import Path
import struct
import sys
import tarfile

root = Path(__file__).resolve().parents[1]
def executable(path):
    binary = path.read_bytes()
    if binary[:6] != b'\x7fELF\x02\x01' or struct.unpack_from('<H', binary, 18)[0] != 62:
        sys.exit('expected a little-endian x86_64 ELF: '+str(path))
    offset, = struct.unpack_from('<Q', binary, 32)
    size, count = struct.unpack_from('<HH', binary, 54)
    if not count or any(struct.unpack_from('<I', binary, offset+i*size)[0] == 3 for i in range(count)):
        sys.exit('unexpected program headers or dynamic interpreter: '+str(path))
    return binary

classroom = Path(sys.argv[1])
files = {'classroom': executable(classroom), 'easytier-ip': executable(classroom.with_name('easytier-ip')),
         'course-cli': executable(classroom.with_name('course-cli')), 'CLI.md': (root/'CLI.md').read_bytes(),
         'ACCEPTANCE.md': (root/'ACCEPTANCE.md').read_bytes()}
for name in ('course-classroom.service', 'course-issuer.service', 'init-managed-env.sh', 'Caddyfile.managed.example', 'teacher-resource.toml', 'student-ingress.toml', 'teacher-profile.py', 'release-lease.py', 'LINUX-X64.md'):
    files[name] = (root/'deploy'/name).read_bytes()
for name in ('check-managed.py', 'check-credentials.py', 'check-resource.py', 'check-teacher-profile.py', 'check-classroom-origin.py', 'check-withdrawal-path.py'):
    files['scripts/'+name] = (root/'scripts'/name).read_bytes()
files['SHA256SUMS'] = ''.join(f'{hashlib.sha256(data).hexdigest()}  {name}\n' for name,data in sorted(files.items())).encode()
archive = root/'dist/linux-x64-test.tar.gz'
archive.parent.mkdir(exist_ok=True)
with archive.open('wb') as output, gzip.GzipFile(fileobj=output,filename='',mode='wb',mtime=0) as gz, tarfile.open(fileobj=gz,mode='w:') as tar:
    for name,data in sorted(files.items()):
        item = tarfile.TarInfo('linux-x64/'+name); item.size = len(data)
        item.mode = 0o755 if name in ('classroom','course-cli','easytier-ip','init-managed-env.sh') else 0o644
        tar.addfile(item,io.BytesIO(data))
archive.with_suffix(archive.suffix+'.sha256').write_text(f'{hashlib.sha256(archive.read_bytes()).hexdigest()}  {archive.name}\n')
print(archive)
