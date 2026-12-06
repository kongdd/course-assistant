// Browser smoke test. Requires Node 22+, Chrome and a built classroom binary. Managed fixture: Unix only.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { access, copyFile, mkdtemp, readFile, rm, symlink, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { once } from 'node:events';
import { createInterface } from 'node:readline';
import { randomUUID } from 'node:crypto';
import { setTimeout as sleep } from 'node:timers/promises';

const managed=process.argv[3]==='--isolated-managed';
if (managed && process.platform === 'win32') throw Error('Managed browser fixture requires Unix; omit --isolated-managed on Windows.');
async function chromePath() {
  if (process.env.CHROME) return process.env.CHROME;
  if (process.platform === 'darwin') return '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome';
  if (process.platform !== 'win32') return 'google-chrome';
  for (const root of [process.env.ProgramFiles, process.env['ProgramFiles(x86)'], process.env.LOCALAPPDATA]) {
    if (!root) continue;
    const file = join(root,'Google','Chrome','Application','chrome.exe');
    try { await access(file); return file; } catch {}
  }
  throw Error('Chrome not found; set CHROME to the path of chrome.exe.');
}
const browser = await chromePath();
const env={...process.env};
if(!managed) delete env.COURSE_ADMIN_RPC;
else if(!/^127\.0\.0\.1:\d+$/.test(env.COURSE_ADMIN_RPC) || !/^tcp:\/\/127\.0\.0\.1:\d+$/.test(env.COURSE_PEER) || !/^http:\/\/localhost:\d+$/.test(env.COURSE_CLASSROOM_URL)) throw Error('isolated local issuer required');
const dir = await mkdtemp(join(tmpdir(), 'course-ui-'));
const token = randomUUID();
let server, chrome, browserClosed, launcher, exited;
async function start(listen) {
  server = spawn(process.argv[2], [], {env:{...env, COURSE_NAME:'UI test', COURSE_WEB_DB:join(dir,'demo.db'), COURSE_WEB_LISTEN:listen, COURSE_TEACHER_TOKEN:token}});
  await once(server,'spawn');
  const lines = createInterface({input:server.stderr,crlfDelay:Infinity});
  for await (const line of lines) {
    const address = line.match(/^listening on (127\.0\.0\.1:\d+)$/)?.[1];
    if (address) return 'http://' + address;
  }
  throw Error('Classroom exited without reporting a listener.');
}
async function quitLauncher() {
  if (launcher && launcher.exitCode === null && launcher.signalCode === null) launcher.stdin.end('q\n');
  if (exited) await exited;
}
const deadline = setTimeout(() => { if(launcher && launcher.exitCode===null) launcher.stdin.end('q\n'); chrome?.kill(); server.kill(); throw Error('UI test timed out'); }, 40000);
try {
  const url = await start(managed ? env.COURSE_WEB_LISTEN : '127.0.0.1:0');
  chrome = spawn(browser, ['--headless', '--disable-gpu', '--no-first-run', '--disable-background-networking', '--remote-debugging-pipe', `--user-data-dir=${join(dir,'profile')}`], { stdio: ['ignore','ignore','ignore','pipe','pipe'], windowsHide: true });
  browserClosed = new Promise(resolve => chrome.once('close',resolve));
  await once(chrome,'spawn');
  chrome.stdio[3].on('error', () => {}); // Browser teardown may close this pipe during a write.
  const pending = new Map(); let buffer = '', seq = 0;
  chrome.stdio[4].setEncoding('utf8').on('data', chunk => {
    buffer += chunk;
    for (let at; (at = buffer.indexOf('\0')) !== -1;) {
      const m = JSON.parse(buffer.slice(0, at)); buffer = buffer.slice(at + 1);
      if (pending.has(m.id)) { pending.get(m.id)(m); pending.delete(m.id); }
    }
  });
  async function call(method, params = {}, sessionId) {
    const id = ++seq; const reply = new Promise(done => pending.set(id, done));
    chrome.stdio[3].write(JSON.stringify({ id, method, params, sessionId }) + '\0');
    const out = await reply; if (out.error) throw Error(out.error.message); return out.result;
  }
  if (managed) await call('Browser.setDownloadBehavior',{behavior:'allow',downloadPath:dir});
  const { targetId } = await call('Target.createTarget',{url:'about:blank'});
  const {sessionId:studentTab} = await call('Target.attachToTarget',{targetId,flatten:true});
  const {targetId:teacherId} = await call('Target.createTarget',{url:'about:blank'});
  const {sessionId:teacherTab} = await call('Target.attachToTarget',{targetId:teacherId,flatten:true});
  let active=studentTab;
  const tab = (method,params) => call(method,params,active);
  async function js(expression) {
    const result = await tab('Runtime.evaluate',{expression,returnByValue:true});
    if (result.exceptionDetails) throw Error(result.exceptionDetails.text); return result.result.value;
  }
  async function wait(expr) { for (let i=0;i<160;i++) { if(await js(expr)) return; await sleep(50); } throw Error('Condition not met: '+expr); }
  // Optional evidence: crop only these public UI regions; never capture credentials or receipt fields.
  const shots=env.COURSE_REPORT_SHOTS;
  async function capture(name, first, last=first) {
    if(!shots) return;
    const clip=await js(`(() => {const a=document.querySelector(${JSON.stringify(first)}).getBoundingClientRect(), b=document.querySelector(${JSON.stringify(last)}).getBoundingClientRect(); return {x:a.left+scrollX,y:a.top+scrollY,width:Math.max(a.right,b.right)-a.left,height:b.bottom-a.top,scale:1};})()`);
    const {data}=await tab('Page.captureScreenshot',{format:'png',clip,captureBeyondViewport:true});
    await writeFile(join(shots,name+'.png'),Buffer.from(data,'base64'));
  }
  if(shots) await tab('Emulation.setDeviceMetricsOverride',{width:1200,height:1000,deviceScaleFactor:1.5,mobile:false});
  await tab('Page.navigate',{url}); await wait(`document.querySelector('#course')?.textContent === 'UI test'`);
  await capture('01-apply','#student h2','#apply-form');
  const guide='#desk-guide';
  async function checkGuide() {
    await js(`document.querySelector('${guide} summary').click()`);
    const text=await js(`document.querySelector('${guide}').innerText`);
    assert.match(text,/看不到画面：检查“屏幕录制”/);
    assert.match(text,/不能操作键鼠：仅在需要操作时检查“辅助功能”/);
    assert.match(text,/你可以拒绝/); assert.match(text,/会话窗口点击断开/);
    assert.match(text,/重连时仍须再次确认/);
    assert.ok(await js(`document.querySelector('${guide}').open && !document.querySelector('${guide} a,${guide} button,${guide} input')`));
    if (!managed) await capture('06-mac-guide',guide);
    await js(`document.querySelector('${guide} summary').click()`);
  }
  await checkGuide();
  async function apply(class_name, student_no, name='Test') {
    await js(`document.querySelector('#receipt').value=''; for(const [n,v] of Object.entries(${JSON.stringify({name,class_name,student_no})}))document.querySelector('[name='+n+']').value=v; document.querySelector('#apply-form').requestSubmit()`);
  }
  // If tab storage is blocked, no unrecoverable submission should be sent.
  await js(`{const set=Storage.prototype.setItem,send=window.fetch;window.sentApplications=0; Storage.prototype.setItem=function(...args){if(this===sessionStorage)throw Error('storage denied');return set.apply(this,args);};window.fetch=(...args)=>{if(args[0].startsWith('/api/apply'))++window.sentApplications;return send(...args);};window.restore=()=>{Storage.prototype.setItem=set;window.fetch=send;};}`);
  await apply('A','002'); await wait(`document.querySelector('#student-message').textContent.includes('未发送申请')`);
  assert.equal(await js(`window.sentApplications`),0); await js(`window.restore()`);
  // Drop a committed response before the application sees it. Reload in the same tab; never log secrets.
  await js(`{const send=window.fetch; window.fetch=async (...args)=>{const r=await send(...args); if(args[0]==='/api/apply-once' && r.status===201){window.lostReceipt=(await r.json()).receipt; throw Error('lost response');} return r;}}`);
  await apply('A','002');
  await wait(`window.lostReceipt && !document.querySelector('#receipt').value && document.querySelector('#student-message').textContent.includes('原标签页')`);
  const lost=await js(`window.lostReceipt`);
  await tab('Page.navigate',{url:'about:blank'}); await wait(`location.href==='about:blank'`);
  await tab('Page.navigate',{url}); await wait(`document.querySelector('#course')?.textContent==='UI test'`);
  await apply('A','002','Changed');
  await wait(`document.querySelector('#student-message').textContent.includes('状态已发生变化') && !document.querySelector('#receipt').value`);
  await apply('A','002');
  await wait(`Boolean(document.querySelector('#receipt').value)`);
  assert.ok(lost === await js(`document.querySelector('#receipt').value`),'retry did not recover the original receipt');
  console.log('PASS: lost application response recovered in the same tab after reload; changed details did not return a receipt');
  let rejectedReceipt;
  for (const [class_name, student_no] of [['A2','003'],['A','001']]) {
    await apply(class_name,student_no);
    await wait(`Boolean(document.querySelector('#receipt').value) && document.querySelector('#student-message').textContent.includes('待审核')`);
    if(class_name==='A2') rejectedReceipt=await js(`document.querySelector('#receipt').value`);
  }
  async function teacherLogin() {
    active=teacherTab;
    await tab('Page.navigate',{url:url+'/teacher'});
    await wait(`location.pathname==='/teacher' && document.querySelector('#teacher')?.hidden===false && document.querySelector('#review-panel').hidden`);
    assert.equal(await js(`document.querySelector('#rows').children.length`),0);
    await js(`document.querySelector('#teacher-key').value=${JSON.stringify(token)}; document.querySelector('#login-form').requestSubmit()`);
    await wait(`!document.querySelector('#refresh').disabled && document.querySelector('#rows').children.length===3`);
  }
  const click=id=>js(`document.getElementById(${JSON.stringify(id)}).click()`);
  const filter=cls=>js(`document.querySelector('#class-filter').value=${JSON.stringify(cls)};document.querySelector('#class-filter').dispatchEvent(new Event('input'))`);
  const table=()=>js(`[...document.querySelectorAll('#rows tr')].map(r=>[...r.cells].slice(1,7).map(c=>c.textContent))`);
  await teacherLogin();
  await click('select-all');
  await js(`window.confirm=text=>{window.batchPrompt=text; return false};document.querySelector('#approve').click()`);
  assert.match(await js(`window.batchPrompt`),/跨 2 个班级通过 3 项/);
  await filter('A');
  assert.deepEqual((await table()).map(row=>row[2]),['002','001']);
  assert.equal(await js(`document.querySelectorAll('#rows input:checked').length`),0);
  await click('select-all'); await capture('02-review','.filters','.table-wrap'); await click('approve');
  await wait(`!document.querySelector('#refresh').disabled && document.querySelector('#teacher-message').textContent.includes('更新了 2 项')`);
  await filter('A2');
  assert.deepEqual((await table()).map(row=>row.slice(1,4)),[['A2','003','待审核']]);
  await click('select-all'); await click('reject');
  await wait(`!document.querySelector('#refresh').disabled && document.querySelector('#teacher-message').textContent.includes('更新了 1 项')`);
  await filter(''); const beforeRestart=await table();
  assert.deepEqual(beforeRestart.map(row=>row[3]),['已通过','已拒绝','已通过']);
  for(const row of beforeRestart) assert.ok(Number.isFinite(Date.parse(row[4])) && Date.parse(row[5])>=Date.parse(row[4]));
  await click('refresh'); await wait(`document.querySelector('#teacher-message').textContent.includes('已刷新')`);
  assert.deepEqual(await table(),beforeRestart);
  active=studentTab;
  await wait(`document.querySelector('#student-message').textContent.includes('申请状态：已通过') && !document.querySelector('#help-panel').hidden`);
  const stopped=once(server,'exit'); server.kill(); await stopped;
  assert.equal(await start(new URL(url).host),url);
  await teacherLogin(); assert.deepEqual(await table(),beforeRestart);
  console.log('PASS C1: approved only A, rejected A2; decisions and both timestamps survived refresh and classroom restart');
  await js(`document.querySelector('#logout').click()`); assert.equal(await js(`document.querySelector('#rows').children.length`),0);
  active=studentTab;
  const myReceipt=await js(`document.querySelector('#receipt').value`);
  await js(`window.beforeReload=true`);
  await tab('Page.reload');
  await wait(`!window.beforeReload && document.querySelector('#course')?.textContent==='UI test' && document.querySelector('#student-message').textContent.includes('申请状态：已通过') && !document.querySelector('#help-panel').hidden`);
  assert.ok(myReceipt === await js(`document.querySelector('#receipt').value`));
  console.log('PASS: reloading the student page restores approval without a manual query');
  async function status(receipt, expected) {
    await js(`document.querySelector('#receipt').value=${JSON.stringify(receipt)};document.querySelector('#receipt').dispatchEvent(new Event('input'));document.querySelector('#status-form').requestSubmit()`);
    await wait(`document.querySelector('#student-message').textContent.includes(${JSON.stringify('申请状态：'+expected)})`);
  }
  await status(rejectedReceipt,'已拒绝');
  assert.ok(await js(`document.querySelector('#help-panel').hidden && document.querySelector('#bundle-panel').hidden`));
  await status(myReceipt,'已通过');
  await js(`{const send=window.fetch; window.statusAttempts=0; window.fetch=(...args)=>{
    if(args[0]==='/api/status' && ++window.statusAttempts===1) return Promise.reject(Error('temporary network loss'));
    return send(...args);
  };window.restoreStatusFetch=()=>{window.fetch=send;};document.querySelector('#status-form').requestSubmit();}`);
  await wait(`window.statusAttempts===1 && document.querySelector('#student-message').textContent.includes('状态未核实') && document.querySelector('#bundle-panel').hidden && document.querySelector('#help-panel').hidden`);
  await wait(`window.statusAttempts>=2 && document.querySelector('#student-message').textContent.includes('申请状态：已通过') && !document.querySelector('#help-panel').hidden`);
  await js(`document.querySelector('#receipt').value='invalid-receipt';document.querySelector('#receipt').dispatchEvent(new Event('input'));document.querySelector('#status-form').requestSubmit()`);
  await wait(`document.querySelector('#student-message').textContent.includes('请重新查询') && document.querySelector('#help-panel').hidden && document.querySelector('#bundle-panel').hidden`);
  const deniedAttempts=await js(`window.statusAttempts`);
  await sleep(4300);
  assert.equal(await js(`window.statusAttempts`),deniedAttempts,'a refused receipt should not keep polling');
  await js(`window.restoreStatusFetch()`);
  await status(myReceipt,'已通过');
  console.log('PASS: transient student status failure closed controls, then recovered; refused receipt stopped polling');
  await js(`{const click=HTMLAnchorElement.prototype.click; window.deskOpens=0;
    HTMLAnchorElement.prototype.click=function(){if(this.href.startsWith('rustdesk:')){++window.deskOpens;return;} click.call(this);};}`);
  await js(`document.querySelector('#help-note').value='Cannot activate'; document.querySelector('#raise').click()`);
  await wait(`!document.querySelector('#cancel-hand').hidden && document.querySelector('#student-message').textContent.includes('未发起远程连接')`);
  const res=await fetch(url+'/api/queue',{headers:{Authorization:'Bearer '+token}});
  assert.equal(res.status,200);
  const [row]= (await res.json()).rows;
  assert.equal(row.note,'Cannot activate'); assert.ok(!('connect_uri' in row) && !('desk' in row));
  await click('cancel-hand');
  await wait(`!document.querySelector('#raise').hidden && document.querySelector('#student-message').textContent.includes('已取消举手')`);
  assert.equal(await js(`window.deskOpens`),0);
  console.log('PASS: classroom help works before activation without opening a remote app');
  if (managed) {
    await wait(`!document.querySelector('#bundle-panel').hidden`);
    await capture('03-join','#bundle-panel','#help-panel');
    await js(`document.querySelector('#download-bundle').click()`);
    let activation;
    for(let i=0;i<60 && !activation;i++){try {activation=await readFile(join(dir,'activation.course'),'utf8');} catch {await sleep(100);}}
    const [version,api,token,end,...extra]=activation.split('\n');
    assert.equal(version,'COURSE-ACTIVATION/1');
    assert.equal(api,url.replace('127.0.0.1','localhost'));
    assert.ok(/^[\da-f]{8}-(?:[\da-f]{4}-){3}[\da-f]{12}$/.test(token));
    assert.equal(end,''); assert.equal(extra.length,0);
    // Exercise the real join/bootstrap protocol without installing a system TUN.
    await copyFile(join(dirname(process.argv[2]),'join'),join(dir,'join'));
    await copyFile(new URL('../deploy/student-ingress.toml',import.meta.url),join(dir,'student-ingress.toml'));
    await symlink(env.COURSE_TEST_CORE,join(dir,'test-core'));
    await writeFile(join(dir,'easytier-core'), `#!/bin/sh\n[ -n "$ET_CREDENTIAL" ] && [ -z "$ET_NETWORK_SECRET" ] || exit 1\ncase " $* " in *' --ipv4 10.144.77.3/24 '*) touch activated ;; *) exit 1 ;; esac\nexec ./test-core --no-tun --private-mode --no-listener --disable-ipv6 --disable-p2p --stun-servers --tcp-stun-servers --disable-tcp-hole-punching --disable-udp-hole-punching --hostname browser-student "$@"\n`, {mode:0o700});
    await writeFile(join(dir,'easytier-cli'),'#!/bin/sh\necho "[]"\n',{mode:0o700});
    launcher=spawn(join(dir,'join'),[],{env:{...process.env,HOME:dir,XDG_DATA_HOME:dir,ET_NETWORK_SECRET:'test-only'},stdio:['pipe','ignore','ignore']});
    exited=once(launcher,'exit');
    for(let i=0;i<60;i++){try{await readFile(join(dir,'activated')); break;}catch{await sleep(100);}}
    await readFile(join(dir,'activated'));
  }
  const note='<img src=x onerror=alert(1)> RustDesk 未启动';
  await js(`document.querySelector('#help-note').value=${JSON.stringify(note)}; document.querySelector('#raise').click()`);
  await wait(`!document.querySelector('#cancel-hand').hidden`);
  if (!managed) {
    const {targetId:otherId} = await call('Target.createTarget',{url:'about:blank'});
    const {sessionId:otherTab} = await call('Target.attachToTarget',{targetId:otherId,flatten:true});
    active=otherTab; await tab('Page.navigate',{url});
    await wait(`document.querySelector('#course')?.textContent==='UI test'`);
    await status(lost,'已通过');
    await js(`document.querySelector('#help-note').value='Second question'; document.querySelector('#raise').click()`);
    await wait(`!document.querySelector('#cancel-hand').hidden`);
  }
  active=teacherTab;
  await tab('Page.navigate',{url:url+'/teacher'}); await wait(`location.pathname === '/teacher' && document.querySelector('#teacher')?.hidden === false`);
  await js(`document.querySelector('#teacher-key').value=${JSON.stringify(token)};document.querySelector('#login-form').requestSubmit()`);
  await wait(`document.querySelector('#hands').textContent.includes(${JSON.stringify(note)})`);
  assert.ok(await js(`!document.querySelector('#hands a, #hands img')`));
  if(managed){
    await wait(`document.querySelector('#hands').textContent.includes('凭证在线') && document.querySelector('#rows').textContent.includes('凭证在线')`);
    await capture('04-hand','#review-panel h3','#queue-notice');
    // Keep the course managed even if both withdrawal and its follow-up roster refresh fail.
    // A stale server response containing an old URI must never surface a control.
    await js(`{window.confirm=()=>true; const send=window.fetch;
      window.fetch=async (...args)=>{
        if(args[0]==='/api/revoke' || args[0]==='/api/requests') throw Error('local test failure');
        const r=await send(...args);
        if(args[0]!=='/api/queue' || !r.ok) return r;
        const data=await r.json();
        for(const row of data.rows){row.connect_uri='rustdesk://connect/10.144.77.3'; row.desk='10.144.77.3';}
        return new Response(JSON.stringify(data));
      };
      window.restoreFetch=()=>{window.fetch=send;};
      document.querySelector('#rows tr:last-child button').click();
    }`);
    await wait(`document.querySelector('#teacher-message').textContent.includes('列表刷新失败') && !document.querySelector('#credential-heading').hidden`);
    await wait(`document.querySelector('#hands').textContent.includes('凭证在线')`);
    assert.ok(await js(`!document.querySelector('#hands a')`));
    await js(`window.restoreFetch()`);
    await quitLauncher();
    await click('refresh');
    await wait(`document.querySelector('#rows').textContent.includes('未见连接') && document.querySelector('#hands').textContent.includes('未见连接')`);
    console.log('PASS: roster failure does not downgrade managed mode or display a stale remote link');
    await js(`document.querySelector('#hands button').click()`);
  } else {
    await wait(`document.querySelector('#hands').children.length===2`);
    await js(`{const send=window.fetch; let hold=true;
      window.fetch=async (...args)=>{
        if(hold && args[0]==='/api/finish'){hold=false; await new Promise(resolve=>window.sendFinish=resolve);}
        return send(...args);
      };
      window.oldFinish=document.querySelector('#hands button'); window.oldFinish.click();
      document.querySelector('#refresh').click();
    }`);
    await wait(`typeof window.sendFinish==='function' && !window.oldFinish.isConnected && document.querySelector('#hands').children.length===2`);
    assert.ok(await js(`document.querySelector('#hands button').disabled && !document.querySelector('#hands li:last-child button').disabled`));
    await js(`window.sendFinish()`);
    await wait(`document.querySelector('#hands').children.length===1 && document.querySelector('#hands').textContent.includes('Second question')`);
    await js(`document.querySelector('#hands button').click()`);
    console.log('PASS: finishing preserves the other help ticket during a stale queue refresh');
  }
  await wait(`document.querySelector('#queue-notice').textContent === '目前没有人举手'`);
  active=studentTab;
  await wait(`document.querySelector('#student-message').textContent.includes('本次课堂求助已结束') && !document.querySelector('#raise').hidden && document.querySelector('#cancel-hand').hidden`);
  console.log('PASS: student tab automatically observed approval and ticket closure without submitting a query');
  if(managed){
    active=teacherTab;
    await js(`window.confirm=()=>true; window.staleRevoke=[...document.querySelectorAll('#rows tr')].find(r=>r.cells[3].textContent==='001').querySelector('button'); window.staleRevoke.click()`);
    await wait(`document.querySelector('#rows').textContent.includes('凭证已撤销（签发端）') && document.querySelector('#teacher-message').textContent.includes('其他节点仍需同步')`);
    await capture('05-revoke','.table-wrap','#teacher-message');
    await js(`window.staleRevoke.dispatchEvent(new Event('click'))`);
    await wait(`document.querySelector('#teacher-message').textContent.includes('本次未重新核查签发器')`);
    active=studentTab;
    await wait(`document.querySelector('#student-message').textContent.includes('已撤销') && document.querySelector('#bundle-panel').hidden && document.querySelector('#help-panel').hidden`);
    await checkGuide(); // Revocation removes join/help controls, not the disconnect instructions.
    console.log('PASS: online and disconnected devices never get a remote link; help text and guidance remain independent of remote sessions');
  }
  // Hold a real status response until the user forgets the receipt. It must not restore controls.
  await js(`(() => {const original=window.fetch; window.fetch=async (...args)=>{const r=await original(...args); if(args[0]==='/api/status') await new Promise(resolve=>window.releaseStatus=resolve); return r;}; document.querySelector('#status-form').requestSubmit()})()`);
  await wait(`typeof window.releaseStatus==='function'`);
  await click('forget'); await js(`window.releaseStatus()`); await sleep(150);
  assert.ok(await js(`!document.querySelector('#receipt').value && document.querySelector('#help-panel').hidden && document.querySelector('#bundle-panel').hidden && document.querySelector('#student-message').textContent.includes('已忘记')`));
  console.log('PASS: forgotten receipt stays cleared after delayed status reply');
  await js(`{const send=window.fetch;window.fetch=async (...args)=>{const r=await send(...args); if(args[0]==='/api/apply-once' && r.status===201) await new Promise(ok=>window.releaseApply=ok);return r;}}`);
  await apply('A','004'); await wait(`typeof window.releaseApply==='function'`);
  await click('forget'); await js(`window.releaseApply()`); await wait(`!document.querySelector('#apply-form button').disabled`);
  assert.ok(await js(`!document.querySelector('#receipt').value && !localStorage.getItem('course-assistant-receipt') && !sessionStorage.getItem('course-assistant-application-retry') && !document.querySelector('[name=student_no]').value`));
  await apply('A','004'); await wait(`document.querySelector('#student-message').textContent.includes('申请已存在')`);
  assert.ok(!await js(`document.querySelector('#receipt').value`));
  console.log('PASS: forgetting an in-flight application clears the retry secret; matching student details alone cannot recover it');
  console.log('PASS: student apply → teacher approve → student raise/cancel → teacher finish');
} finally {
  clearTimeout(deadline); await quitLauncher();
  if (chrome?.pid && chrome.exitCode===null && chrome.signalCode===null) {
    chrome.stdio[3].write('{"id":0,"method":"Browser.close"}\0');
    await Promise.race([browserClosed,sleep(3000,undefined,{ref:false})]);
    if (chrome.exitCode===null && chrome.signalCode===null) chrome.kill();
    await browserClosed;
  }
  if (server?.pid && server.exitCode===null && server.signalCode===null) {
    const done=once(server,'exit'); server.kill(); await done;
  }
  await rm(dir,{recursive:true,force:true,maxRetries:4,retryDelay:250});
}
