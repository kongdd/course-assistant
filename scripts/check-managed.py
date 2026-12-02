"""Managed enrollment and withdrawal across a separate issuer, teacher and two students."""
import json
import os
import pathlib
import runpy
import secrets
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


def check(binary):
    with tempfile.TemporaryDirectory(prefix='managed-course-') as tmp, ExitStack() as stack:
        root = pathlib.Path(tmp)
        def resource(marker):
            web=stack.enter_context(et['ThreadingHTTPServer'](('127.0.0.1',0),et['Resource']))
            web.marker=marker
            threading.Thread(target=web.serve_forever,daemon=True).start(); stack.callback(web.shutdown)
            return web.server_port
        teacher_marker,student_marker=et['CONTENT'],secrets.token_hex(12).encode()
        course_port,student_port=resource(teacher_marker),resource(student_marker)
        rpc,listen,tr,tl,ar,af,br,bf,reverse_a,reverse_b,web_port=et['local_ports'](11)
        peer=f'tcp://127.0.0.1:{listen}'; teacher_peer=f'tcp://127.0.0.1:{tl}'
        for label in ('issuer','teacher','student','other','control'): (root/label).mkdir()
        stack.enter_context(node(root/'issuer','course-issuer','10.144.77.2/24',rpc,{'ET_NETWORK_SECRET':et['SECRET']},
            ['--bind-device','false','-l',peer,'--credential-file',str(root/'keys')]))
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
                 COURSE_CLASSROOM_URL=f'http://localhost:{web_port}',ET_NETWORK_NAME=et['NET'],COURSE_PEER=peer)
        def start():
            p=stack.enter_context(subprocess.Popen([binary],env=env,stdout=subprocess.DEVNULL,stderr=subprocess.PIPE,text=True))
            stack.callback(lambda: p.terminate() if p.poll() is None else None)
            line=p.stderr.readline().strip()
            if not line.startswith('listening on 127.0.0.1:'): raise RuntimeError('classroom did not start')
            return p,int(line.rsplit(':',1)[1])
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
        post('bundle',a,{},403); post('review',teacher,{'ids':[3],'decision':'rejected'}); post('bundle',c,{},403)
        post('review',teacher,{'ids':[1,2],'decision':'approved'})
        config=post('bundle',a,{})
        assert set(config)=={'api','activation'} and config['api']==env['COURSE_CLASSROOM_URL']
        token=config['activation']
        device={'device_id':str(uuid4()),'device_key':str(uuid4())}
        def activate(token,device,status=200):return post('activate',token,device,status)
        activate(a,device,403); activate(b,device,403); activate(c,device,403)
        post('raise',a,{},409)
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
        assert states()[0]=={'1':'unseen','2':'unbound'}
        other=post('bundle',b,{})['activation']; activate(other,device,403)
        second=activate(other,{'device_id':str(uuid4()),'device_key':str(uuid4())})
        assert second['ip']=='10.144.77.4'
        post('raise',a,{'desk':second['ip']},400); post('raise',a,{'desk':'123456789'},400); post('raise',a,{})
        proc.terminate(); proc.wait(5); proc,port=start()
        assert post('bundle',a,{})['activation']==token and activate(token,device)==config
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
                return [(row['ticket'],row['student'],row['desk'],row['connect_uri']) for row in rows]
            def expected(ticket,student,ip): return (ticket,student,ip,'rustdesk://connect/'+ip+'?request-approval=true')
            other_row=expected(other_ticket,2,second['ip'])
            assert first_ticket!=other_ticket and tickets()==[expected(first_ticket,1,config['ip']),other_row]
            assert as_student('cancel',a,{'ticket':other_ticket},1)=={'status':404,'error':'missing'}
            assert as_teacher('finish',{'ticket':first_ticket})=={'ok':True} and tickets()==[other_row]
            new_ticket=as_student('raise',a,{})['ticket']; assert new_ticket!=first_ticket
            assert as_teacher('finish',{'ticket':first_ticket},1)=={'status':404,'error':'missing'}
            assert tickets()==[other_row,expected(new_ticket,1,config['ip'])]
            cli_path.unlink(); unknown,hands=states()
            assert unknown=={'1':'unknown','2':'unknown'} and [h['ticket'] for h in hands]==[other_ticket,new_ticket]
            assert all(h['connect_uri'] is None for h in hands)
            cli_path.symlink_to(et['CLI'])
            with stream(af,teacher_marker) as outgoing,stream(reverse_a,student_marker) as incoming:
                post('revoke',b,{'id':1},401)
                cli_path.unlink(); post('revoke',teacher,{'id':1},503); post('bundle',a,{},403); activate(token,device,403)
                cli_path.symlink_to(et['CLI']); decision=post('revoke',teacher,{'id':1}); ack=monotonic()
                assert decision=={'ok':True,'resource_disconnect_verified':False}
                post('bundle',a,{},403); activate(token,device,403)
                wait_cut('student',af,reverse_a,ack); cut(outgoing,teacher_marker); cut(incoming,student_marker)
        with first(): saved_denied(af,reverse_a)
        assert states()[0]=={'2':'verified'} and tickets()==[other_row]
        assert as_student('status',b)=={'status':'approved','ticket':other_ticket}
        assert as_student('cancel',b,{'ticket':other_ticket})=={'ticket':None} and tickets()==[]
        print('PASS CLI: distinct targets and FIFO tickets; foreign cancel and stale finish refused; unrelated ticket survives withdrawal',flush=True)
        assert path(br)=='relay(2)' and fetch(bf) and fetch(reverse_b,student_marker), 'unrelated relay path lost'
        with stream(bf,teacher_marker) as outgoing,stream(reverse_b,student_marker) as incoming:
            post('revoke',teacher,{'id':2}); wait_cut('other',bf,reverse_b,monotonic())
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
            conn.request('GET','/internal/leased-octets',headers={'Host':f'localhost:{port}'})
            assert conn.getresponse().status==404, 'snapshot exposed via non-operator Host'
        # The independent teacher already observed both old and fresh sessions denied above.
        proc.terminate(); proc.wait(5)
        project=pathlib.Path(__file__).resolve().parents[1]
        tool=runpy.run_path(str(next(p for p in (project/'deploy/release-lease.py',project/'release-lease.py') if p.is_file())))
        def release(student=1,ip='10.144.77.3',verified=True,network=et['NET']):
            return tool['maintain'](root/'db',lambda *args:et['cli'](rpc,*args),network,student,ip,verified)
        def refused(**args):
            try: release(**args)
            except tool['Refused']: return
            raise AssertionError('unexpected lease release')
        refused()  # Teacher still online: not a quiet maintenance window.
        teacher_nodes.close(); until(lambda:len(et['cli'](rpc,'peer'))==1,'issuer-only maintenance window')
        refused(student=4,ip='10.144.77.5'); refused(ip='10.144.77.4'); refused(verified=False); refused(network='wrong-course')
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
