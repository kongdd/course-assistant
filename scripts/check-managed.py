"""Managed enrollment and withdrawal across a separate issuer, teacher and two students."""
import json
import os
import pathlib
import runpy
import secrets
import shlex
import sqlite3
import subprocess
import sys
import tempfile
import threading
from time import monotonic, sleep
from contextlib import ExitStack, closing, contextmanager
from http.client import HTTPConnection, HTTPException
from uuid import uuid4

et = runpy.run_path(str(pathlib.Path(__file__).with_name('check-credentials.py')))
field = runpy.run_path(str(pathlib.Path(__file__).with_name('check-withdrawal-path.py')))
node, fetch, until = (et[k] for k in ('node', 'fetch', 'until'))


@contextmanager
def stream(port, marker):
    """A positive control on this exact TCP connection; never silently reconnect."""
    with closing(HTTPConnection('127.0.0.1',port,timeout=2)) as conn:
        conn.request('GET','/before')
        assert conn.getresponse().read()==marker+b'/before' and conn.sock
        conn.auto_open=False
        yield conn


def cut(conn,marker):
    challenge='/after-'+secrets.token_hex(6)
    try:
        conn.request('GET',challenge)
        if conn.getresponse().read()==marker+challenge.encode(): raise RuntimeError('withdrawn session still reads resource')
    except (HTTPException,OSError): pass


class CourseResource(et['Resource']):
    def do_GET(self):
        if self.path.startswith('/probe/'):
            field['Resource'].do_GET(self)
        else:
            super().do_GET()


def check(binary):
    with tempfile.TemporaryDirectory(prefix='managed-course-') as tmp, ExitStack() as stack:
        root = pathlib.Path(tmp)
        def resource(marker, handler=et['Resource']):
            web=stack.enter_context(et['ThreadingHTTPServer'](('127.0.0.1',0),handler))
            web.marker=marker
            threading.Thread(target=web.serve_forever,daemon=True).start(); stack.callback(web.shutdown)
            return web.server_port
        teacher_marker,student_marker=et['CONTENT'],secrets.token_hex(12).encode()
        course_port,student_port=resource(teacher_marker,CourseResource),resource(student_marker)
        healthy=field['observe'](('127.0.0.1',course_port),None,lambda:True,seconds=0)
        assert healthy['existing']==healthy['fresh']=='reply'
        assert field['observe'](('127.0.0.1',course_port),None,lambda:False)=={'result':'no_ack_marker'}
        with closing(field['connection'](('127.0.0.1',student_port),None)) as wrong:
            assert field['send'](wrong)=='unexpected_response'
        rpc,listen,tr,tl,ar,af,br,bf,reverse_a,reverse_b,web_port=et['local_ports'](11)
        peer=f'tcp://127.0.0.1:{listen}'; teacher_peer=f'tcp://127.0.0.1:{tl}'
        for label in ('issuer','teacher','student','other','control'): (root/label).mkdir()
        issuer_id=str(uuid4()); issuer_cfg=root/'issuer-id.toml'
        issuer_cfg.write_text(f'instance_id = "{issuer_id}"\n')
        stack.enter_context(node(root/'issuer','course-issuer','10.144.77.2/24',rpc,{'ET_NETWORK_SECRET':et['SECRET']},
            ['--config-file',str(issuer_cfg),'--instance-name',et['NET'],'--bind-device','false','-l',peer,'--credential-file',str(root/'keys')]))
        teacher_cred=et['cli'](rpc,'credential','generate','--ttl','300','--reusable','false')['credential_secret']
        teacher_nodes=stack.enter_context(ExitStack())
        def start_teacher(listening):
            teacher_nodes.close()
            listeners=['-l',teacher_peer] if listening else ['--no-listener']
            teacher_nodes.enter_context(node(root/'teacher','teacher','10.144.77.1/24',tr,{'ET_CREDENTIAL':teacher_cred},
                [*listeners,'--bind-device','false','-p',peer,'--tcp-whitelist',str(course_port),'--port-forward',
                 f'tcp://127.0.0.1:{reverse_a}/10.144.77.3:{student_port}',f'tcp://127.0.0.1:{reverse_b}/10.144.77.4:{student_port}']))
        start_teacher(True)
        teacher=secrets.token_hex(32)
        cli_path = root/'trusted-easytier-cli'; cli_path.symlink_to(et['CLI'])
        env=dict(et['ENV'],COURSE_TEACHER_TOKEN=teacher,COURSE_NAME='demo',COURSE_WEB_LISTEN=f'127.0.0.1:{web_port}',
                 COURSE_WEB_DB=str(root/'db'),COURSE_ADMIN_RPC=f'127.0.0.1:{rpc}',COURSE_EASYTIER_CLI=str(cli_path),
                 COURSE_CLASSROOM_URL=f'http://localhost:{web_port}',ET_NETWORK_NAME=et['NET'],COURSE_PEER=peer,
                 COURSE_ISSUER_INSTANCE_ID=issuer_id)
        def start():
            p=stack.enter_context(subprocess.Popen([binary],env=env,stdout=subprocess.DEVNULL,stderr=subprocess.PIPE,text=True))
            stack.callback(lambda: p.terminate() if p.poll() is None else None)
            line=p.stderr.readline().strip()
            if not line.startswith('listening on 127.0.0.1:'): raise RuntimeError('classroom did not start')
            return p,int(line.rsplit(':',1)[1])
        failed=subprocess.run([binary],env=dict(env,ET_NETWORK_NAME='not-the-issuer'),capture_output=True,timeout=10)
        assert failed.returncode and b'cannot confirm configured course issuer' in failed.stderr
        with closing(sqlite3.connect(root/'db')) as db:
            assert db.execute('SELECT count(*) FROM course_authority').fetchone()==(0,)
            assert db.execute('SELECT count(*) FROM course_issuer_pin').fetchone()==(0,)
            assert db.execute('SELECT count(*) FROM enrollment_course').fetchone()==(0,)
        proc,port=start()
        def restart_at(issuer):
            nonlocal proc,port
            proc.terminate(); proc.wait(5)
            env['COURSE_ADMIN_RPC']=f'127.0.0.1:{issuer}'
            proc,port=start()
        def post(path,token,data,expected=200):
            with closing(HTTPConnection('127.0.0.1',port,timeout=12)) as c:
                c.request('POST','/api/'+path,json.dumps(data),{'Authorization':'Bearer '+token,'Content-Type':'application/json'})
                r=c.getresponse()
                if r.status!=expected: raise RuntimeError(f'{path}: expected {expected}, got {r.status}')
                return json.loads(r.read())
        def states():
            with closing(HTTPConnection('127.0.0.1',port,timeout=12)) as conn:
                conn.request('GET','/api/queue',headers={'Authorization':'Bearer '+teacher})
                resp=conn.getresponse(); assert resp.status==200
                data=json.loads(resp.read()); return data['presence'],data['rows']
        def agent(cmd, auth_env, key, body=None, code=0):
            p=subprocess.run([pathlib.Path(binary).with_name('course-cli'),cmd],input=json.dumps(body) if body is not None else '',
                env={'COURSE_CLI_URL':env['COURSE_CLASSROOM_URL'],auth_env:key}, capture_output=True,text=True,timeout=12)
            assert p.returncode==code and not (p.stdout if code else p.stderr), 'CLI result/stream mismatch: '+cmd
            return json.loads(p.stderr if code else p.stdout)
        def as_teacher(cmd,body=None,code=0): return agent(cmd,'COURSE_CLI_TEACHER_TOKEN',teacher,body,code)
        def as_student(cmd,key,body=None,code=0): return agent(cmd,'COURSE_CLI_RECEIPT',key,body,code)
        def enroll(n):return post('apply','',{'course':'demo','name':'Test','class_name':'A','student_no':str(n)},201)['receipt']
        a,b,c=map(enroll,(1,2,3))
        post('bundle',a,{},403); post('revoke',teacher,{'id':1},409)
        post('review',teacher,{'ids':[3],'decision':'rejected'}); post('bundle',c,{},403)
        post('revoke',teacher,{'id':3},409); post('revoke',teacher,{'id':999},409)
        post('review',teacher,{'ids':[1,2],'decision':'approved'})
        config=post('bundle',a,{})
        assert set(config)=={'api','activation'} and config['api']==env['COURSE_CLASSROOM_URL']
        token=config['activation']
        device={'device_id':str(uuid4()),'device_key':str(uuid4())}
        def activate(token,device,status=200):return post('activate',token,device,status)
        activate(a,device,403); activate(b,device,403); activate(c,device,403)
        ticket=post('raise',a,{'note':'Cannot activate'})['ticket']
        row,=as_teacher('queue')['rows']
        assert row['ticket']==ticket and row['note']=='Cannot activate' and 'connect_uri' not in row
        post('help-device',token,{**device,'ticket':ticket,'ready':True},404)
        cli_path.unlink(); activate(token,device,503); cli_path.symlink_to(et['CLI'])
        activate(token,dict(device,device_key=str(uuid4())),403)
        activate(token,dict(device,device_id=str(uuid4())),403)
        # Simulate issuer/DB policy drift in this disposable course. generate(id) reuses it.
        with closing(sqlite3.connect(root/'db')) as db:
            grant_id,=db.execute('SELECT credential_id FROM grants WHERE student=1').fetchone()
        for ttl,reusable,opts in [('300','true',[]), ('300','false',['--groups','qa-only']),
                ('300','false',['--allow-relay']), ('300','false',['--allowed-proxy-cidrs','192.0.2.0/24']),
                ('86400','false',[])]:
            et['cli'](rpc,'credential','generate','--credential-id',grant_id,'--ttl',ttl,'--reusable',reusable,*opts)
            assert activate(token,device,503)=={'error':'unavailable'}, 'unexpected activation response fields'
            assert et['cli'](rpc,'credential','revoke',grant_id)['success']
        print('PASS: activation withheld for reusable, grouped, relay, proxy and overlong issuer grants',flush=True)
        config=activate(token,device)
        assert config['ip']=='10.144.77.3' and config['peer']==peer and config['network_name']==et['NET']
        try:
            until(lambda:states()[0]=={'1':'unseen','2':'unbound'},'issuer saw the new unused grant and the unbound application',20)
        except RuntimeError:
            # No output bodies, grants, IDs or command arguments in the diagnostic.
            for cmd in (['credential','peers'],['peer']):
                started=monotonic(); p=subprocess.run([cli_path,'-p',env['COURSE_ADMIN_RPC'],'-i',issuer_id,'-o','json',*cmd],env={},capture_output=True,timeout=10)
                print(f'COURSE-QA-DIAG {cmd[-1]} status {p.returncode} ms {int((monotonic()-started)*1000)} bytes {len(p.stdout)}',flush=True)
            raise
        other=post('bundle',b,{})['activation']; activate(other,device,403)
        other_device={'device_id':str(uuid4()),'device_key':str(uuid4())}
        second=activate(other,other_device)
        assert second['ip']=='10.144.77.4'
        post('raise',a,{'desk':second['ip']},400); post('raise',a,{'desk':'123456789'},400)
        proc.terminate(); proc.wait(5)
        # Simulate a stopped pre-pin fixture, preserving network, application, lease and grant records.
        with closing(sqlite3.connect(root/'db')) as db, db:
            db.executescript('DROP TABLE course_issuer_pin; DROP TABLE enrollment_course;')
        failed=subprocess.run([binary],env=dict(env,COURSE_NAME='wrong-course'),capture_output=True,timeout=10)
        assert failed.returncode and b'database belongs to another course or contains mixed courses' in failed.stderr
        with closing(sqlite3.connect(root/'db')) as db:
            assert db.execute('SELECT count(*) FROM enrollment_course').fetchone()==(0,)
            assert db.execute('SELECT count(*) FROM course_issuer_pin').fetchone()==(0,)
        proc,port=start()
        assert as_student('status',a)['ticket']==ticket
        assert post('bundle',a,{})['activation']==token and activate(token,device)==config
        with closing(sqlite3.connect(root/'db')) as db:
            assert db.execute('SELECT network FROM course_authority').fetchall()==[(et['NET'],)]
            assert db.execute('SELECT instance_id FROM course_issuer_pin').fetchall()==[(issuer_id,)]
            assert db.execute('SELECT name FROM enrollment_course').fetchall()==[('demo',)]
        print('PASS: pre-upgrade course/issuer binding refused a rename and preserved approvals, tickets, tokens, leases and grants',flush=True)
        activate(token,dict(device,device_key=str(uuid4())),403)
        def student(label,cfg,mgmt,forward,direct=False):
            peers=[peer,teacher_peer] if direct else [peer]
            return node(root/label,label,cfg['ip']+'/24',mgmt,{'ET_CREDENTIAL':cfg['credential']},
                        ['--no-listener','--bind-device','false','-p',*peers,'--tcp-whitelist',str(student_port),'--port-forward',
                         f'tcp://127.0.0.1:{forward}/10.144.77.1:{course_port}'])
        def path(mgmt):
            return next((r['cost'] for r in et['cli'](mgmt,'peer') if r['ipv4']=='10.144.77.1' and r['hostname']=='teacher'),None)
        def blocked(forward,reverse):return not fetch(forward) and not fetch(reverse,student_marker)
        def saved_denied(forward,reverse):
            end=monotonic()+5
            while monotonic()<end:
                assert blocked(forward,reverse),'saved credential regained access'
                sleep(.25)
        def wait_cut(label,forward,reverse,start):
            # An issuer ACK does not mean a distinct resource has learned the decision.
            until(lambda:not any(r['hostname']==label for r in et['cli'](tr,'peer')) and blocked(forward,reverse),
                  label+' withdrawal at independent teacher',15)
            print(f'Observed teacher route and both fresh data paths closed {monotonic()-start:.2f}s after issuer ACK ({label})',flush=True)
        observer=stack.enter_context(ExitStack()); observer.enter_context(student('other',second,br,bf))
        def first():return student('student',config,ar,af,True)
        with first():
            until(lambda:path(ar)=='p2p' and path(br)=='relay(2)' and fetch(af) and fetch(bf)
                  and fetch(reverse_a,student_marker) and fetch(reverse_b,student_marker),'student-view p2p and relay(2), bidirectional data')
            # Reopen the independent teacher on the same VIP, with no direct listener.
            # Neither student restarts or edits its configuration. Probe fresh TCP sessions.
            start_teacher(False)
            until(lambda:path(ar)=='relay(2)' and fetch(af) and fetch(reverse_a,student_marker), 'direct path lost: same student reaches teacher via relay')
            start_teacher(True)
            until(lambda:path(ar)=='p2p' and fetch(af) and fetch(reverse_a,student_marker), 'direct listener restored: same student returns to p2p')
            print('PASS: same student process and lease, teacher path p2p → relay(2) → p2p with bidirectional HTTP',flush=True)
            until(lambda:states()[0]=={'1':'verified','2':'verified'},'credential IDs, peer IDs and leased IPs verified')
            first_ticket=as_student('status',a)['ticket']; other_ticket=as_student('raise',b,{})['ticket']
            def tickets():
                rows=as_teacher('queue')['rows']
                assert all('connect_uri' not in row and 'desk' not in row for row in rows)
                return [row['ticket'] for row in rows]
            assert first_ticket!=other_ticket and tickets()==[first_ticket,other_ticket]
            assert as_student('cancel',a,{'ticket':other_ticket},1)=={'status':404,'error':'missing'}
            assert as_teacher('finish',{'ticket':first_ticket})=={'ok':True} and tickets()==[other_ticket]
            new_ticket=as_student('raise',a,{})['ticket']; assert new_ticket!=first_ticket
            assert as_teacher('finish',{'ticket':first_ticket},1)=={'status':404,'error':'missing'}
            assert tickets()==[other_ticket,new_ticket]
            print('PASS: classroom help works before activation and exposes no remote target even when both devices are online',flush=True)
            cli_path.unlink(); unknown,hands=states()
            assert unknown=={'1':'unknown','2':'unknown'} and [h['ticket'] for h in hands]==[other_ticket,new_ticket]
            assert all('connect_uri' not in h for h in hands)
            cli_path.symlink_to(et['CLI'])
            with stream(af,teacher_marker) as outgoing,stream(reverse_a,student_marker) as incoming:
                post('revoke',b,{'id':1},401)
                # A healthy but unrelated loopback issuer also answers credential list with {}.
                wrong_rpc,=et['local_ports'](1); wrong_id=str(uuid4())
                wrong=root/'wrong-issuer'; wrong.mkdir(); wrong_cfg=wrong/'issuer-id.toml'
                wrong_cfg.write_text(f'instance_id = "{wrong_id}"\n')
                with node(wrong,'course-issuer','10.144.77.2/24',wrong_rpc,{'ET_NETWORK_SECRET':secrets.token_hex(32)},
                          ['--no-listener','--config-file',str(wrong_cfg),'--instance-name',et['NET'],'--credential-file',str(wrong/'keys')]):
                    wrong_info=et['cli'](wrong_rpc,'node','info')
                    assert wrong_info['inst_id']==wrong_id
                    restart_at(wrong_rpc)
                    assert et['cli'](wrong_rpc,'credential','list')=={}
                    assert activate(token,device,503)=={'error':'unavailable'}
                    assert et['cli'](wrong_rpc,'credential','list')=={}, 'wrong issuer was modified'
                    unknown,hands=states(); assert unknown=={'1':'unknown','2':'unknown'} and all('connect_uri' not in h for h in hands)
                    assert post('revoke',teacher,{'id':1},503)=={'error':'unavailable'}
                    assert as_student('status',a)=={'status':'revoking','ticket':None}
                    post('bundle',a,{},403); activate(token,device,403)
                    assert fetch(af), 'wrong issuer must not be confused with independently verified resource denial'
                    proc.terminate(); proc.wait(5)
                    for cfg,reason in [(dict(env,ET_NETWORK_NAME='wrong-network'),'different course issuer network'),
                                       (dict(env,COURSE_ISSUER_INSTANCE_ID=wrong_id),'different course issuer instance'),
                                       ({k:v for k,v in env.items() if k!='COURSE_ADMIN_RPC'},'requires COURSE_ADMIN_RPC')]:
                        p=subprocess.run([binary],env=cfg,capture_output=True,timeout=5)
                        assert p.returncode and reason.encode() in p.stderr, 'wrong course or downgrade accepted'
                    env['COURSE_ADMIN_RPC']=f'127.0.0.1:{rpc}'; proc,port=start()
                decision=post('revoke',teacher,{'id':1}); ack=monotonic()
                print('PASS: wrong reachable issuer with the same name could not issue or acknowledge withdrawal; DB refused reassignment and downgrade',flush=True)
                assert decision=={'ok':True,'resource_disconnect_verified':False}
                post('bundle',a,{},403); activate(token,device,403)
                wait_cut('student',af,reverse_a,ack); cut(outgoing,teacher_marker); cut(incoming,student_marker)
        with first(): saved_denied(af,reverse_a)
        # Lose the first response from the agent's perspective, then restart without the CLI.
        restart_at(rpc); cli_path.unlink()
        try:
            assert as_teacher('revoke',{'id':1})=={'ok':True,'already_revoked':True,'resource_disconnect_verified':False}
            assert as_student('status',a)=={'status':'revoked','ticket':None}
            assert post('revoke',a,{'id':1},401)=={'error':'unauthorized'}
        finally:
            cli_path.symlink_to(et['CLI'])
        print('PASS: replay after restart reported recorded withdrawal without an issuer call; student replay denied',flush=True)
        assert states()[0]=={'2':'verified'} and tickets()==[other_ticket]
        assert as_student('status',b)=={'status':'approved','ticket':other_ticket}
        assert as_student('cancel',b,{'ticket':other_ticket})=={'ticket':None} and tickets()==[]
        print('PASS CLI: FIFO help tickets; foreign cancel and stale finish refused; unrelated ticket survives withdrawal',flush=True)
        assert path(br)=='relay(2)' and fetch(bf) and fetch(reverse_b,student_marker), 'unrelated relay path lost'
        with stream(bf,teacher_marker) as outgoing,stream(reverse_b,student_marker) as incoming:
            def confirmed():
                nonlocal ack
                # Actual issuer mutation succeeds, but the required follow-up read is unavailable.
                cli_path.unlink()
                cli_path.write_text('#!/bin/sh\ncase "$*" in *" credential list") exit 1;; esac\nexec '+shlex.quote(et['CLI'])+' "$@"\n'); cli_path.chmod(0o700)
                post('revoke',teacher,{'id':2},503)
                assert as_student('status',b)=={'status':'revoking','ticket':None}
                cli_path.unlink(); cli_path.symlink_to(et['CLI'])
                decision=post('revoke',teacher,{'id':2}); ack=monotonic()
                assert decision=={'ok':True,'resource_disconnect_verified':False}
                return True
            report=field['observe'](('127.0.0.1',bf),None,confirmed)
            assert report['existing']==report['fresh']=='no_reply'
            assert field['observe'](('127.0.0.1',bf),None,lambda:False)=={'result':'no_baseline'}
            wait_cut('other',bf,reverse_b,ack)
            print('PASS: field probe observed loss of the original and fresh TCP path after a real isolated withdrawal',flush=True)
            print('PASS: lost removal confirmation stayed retryable until the named issuer reported absence',flush=True)
            cut(outgoing,teacher_marker); cut(incoming,student_marker)
        observer.close()
        with student('other',second,br,bf): saved_denied(bf,reverse_b)
        # Positive control: the teacher service and relay path have not failed.
        approved=enroll(4); post('review',teacher,{'ids':[4],'decision':'approved'})
        fresh=activate(post('bundle',approved,{})['activation'],{'device_id':str(uuid4()),'device_key':str(uuid4())})
        assert fresh['ip']=='10.144.77.5'
        with student('control',fresh,br,bf): until(lambda:path(br)=='relay(2)' and fetch(bf),'positive relay control after both withdrawals')
        with closing(HTTPConnection('127.0.0.1',port,timeout=5)) as conn:
            conn.request('GET','/internal/leased-octets'); resp=conn.getresponse()
            assert resp.status==200 and json.loads(resp.read())==[3,4,5], 'revocation lost offline lease'
            conn.request('GET','/internal/lease-authority'); response=conn.getresponse()
            assert response.status==200 and json.loads(response.read())=={'issuer_id':issuer_id,'leases':[3,4,5]}
            for internal in ('leased-octets','lease-authority'):
                conn.request('GET','/internal/'+internal,headers={'Host':f'localhost:{port}'})
                response=conn.getresponse(); assert response.status==404, 'snapshot exposed via non-operator Host'
                response.read()
        # The independent teacher already observed both old and fresh sessions denied above.
        proc.terminate(); proc.wait(5)
        project=pathlib.Path(__file__).resolve().parents[1]
        tool=runpy.run_path(str(next(p for p in (project/'deploy/release-lease.py',project/'release-lease.py') if p.is_file())))
        def release(student=1,ip='10.144.77.3',verified=True,course='demo',network=et['NET'],instance=issuer_id,call=None):
            return tool['maintain'](root/'db',call or (lambda *args:et['cli'](rpc,*args)),course,network,instance,student,ip,verified)
        def wrong_instance(*cmd):
            assert cmd==('node','info'), 'must not rely on mismatched issuer grant or peer listings'
            return wrong_info
        def refused(**args):
            try: release(**args)
            except tool['Refused']: return
            raise AssertionError('unexpected lease release')
        refused()  # Teacher still online: not a quiet maintenance window.
        teacher_nodes.close(); until(lambda:len(et['cli'](rpc,'peer'))==1,'issuer-only maintenance window')
        refused(student=4,ip='10.144.77.5'); refused(ip='10.144.77.4'); refused(verified=False); refused(network='wrong-course')
        refused(instance=wrong_id); refused(call=wrong_instance)
        def no_rpc(*_): raise AssertionError('must refuse database mismatch before consulting issuer')
        refused(course='renamed',call=no_rpc)
        refused(course='renamed',ip=None,verified=False,call=no_rpc)
        with closing(sqlite3.connect(root/'db')) as db:
            with db: db.execute('DELETE FROM enrollment_course')
            refused(call=no_rpc)
            with db:
                db.execute("INSERT INTO enrollment_course VALUES (1,'demo')")
                db.execute("UPDATE enrollments SET course='foreign' WHERE id=2")
            refused(call=no_rpc)
            with db: db.execute("UPDATE enrollments SET course='demo' WHERE id=2")
            assert db.execute('SELECT octet FROM leases ORDER BY octet').fetchall()==[(3,),(4,),(5,)]
        inspect=tool['configured_authority']; config=f'ET_NETWORK_NAME={et["NET"]}\nCOURSE_ISSUER_INSTANCE_ID={issuer_id}\n'
        assert inspect(config+'COURSE_NAME=课程  试用\n')==('课程  试用',et['NET'],issuer_id)
        for suffix in ('','COURSE_NAME="demo"','COURSE_NAME=demo\n COURSE_NAME=renamed'):
            try: inspect(config+suffix)
            except tool['Refused']: continue
            raise AssertionError('maintenance accepted missing or ambiguous course settings')
        print('PASS: release refuses wrong/mixed/unpinned course state or a mismatched issuer',flush=True)
        et['cli'](rpc,'credential','generate','--credential-id',grant_id,'--ttl','60','--reusable','false')
        refused(); et['cli'](rpc,'credential','revoke',grant_id)
        assert release(ip=None,verified=False)=='10.144.77.3'
        with closing(sqlite3.connect(root/'db')) as db:
            def leases(): return db.execute('SELECT octet FROM leases ORDER BY octet').fetchall()
            assert leases()==[(3,),(4,),(5,)]
            assert release()=='10.144.77.3' and leases()==[(4,),(5,)]
            refused(); assert db.execute('SELECT student,octet FROM lease_releases').fetchall()==[(1,3)]
        proc,port=start(); activate(token,device,403); post('bundle',a,{},403)
        next_receipt=enroll(5); post('review',teacher,{'ids':[5],'decision':'approved'})
        bootstrap=post('bundle',next_receipt,{})['activation']; activate(bootstrap,device,403)
        assert activate(bootstrap,{'device_id':str(uuid4()),'device_key':str(uuid4())})['ip']=='10.144.77.3'
        refused(); print('PASS: explicit audited release only after withdrawal; new device gets .3, old binding and other leases retained',flush=True)
        if '--browser' in sys.argv[2:]:
            ui_port,=et['local_ports'](1)
            env.update(COURSE_TEST_CORE=et['CORE'], COURSE_WEB_LISTEN=f'127.0.0.1:{ui_port}',COURSE_CLASSROOM_URL=f'http://localhost:{ui_port}')
            subprocess.run(['node',str(pathlib.Path(__file__).with_name('check-classroom.mjs')),binary,'--isolated-managed'],env=env,check=True,timeout=45)
        print('PASS: device key + UUID + lease persist; spoofed help target refused; pending/rejected denied; withdrawal cuts existing TCP and fresh requests in both directions at independent teacher, p2p and relay(2); saved credentials denied; unrelated student unaffected')

if __name__=='__main__':
    if not __debug__: sys.exit('assertions required')
    check(os.path.abspath(sys.argv[1]))
