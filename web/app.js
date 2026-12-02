'use strict';

const $ = id => document.getElementById(id);
const errors = {
  invalid: '输入无效，请检查后重试。', duplicate: '申请已存在，请使用已有回执查询。',
  conflict: '状态已发生变化，请刷新后重试。', missing: '未找到相关记录。',
  unauthorized: '凭证无效或无权访问。', forbidden: '无权执行此操作。',
  unavailable: '此功能暂不可用。', internal: '服务器发生错误，请稍后重试。'
};
const statusText = value => ({ pending: '待审核', approved: '已通过', rejected: '已拒绝', revoking: '已禁止激活，等待签发器确认', revoked: '凭证已撤销（签发端）' }[value] || String(value ?? '未知'));
async function request(path, options = {}) {
  let response;
  try { response = await fetch(path, { cache: 'no-store', ...options }); }
  catch { throw new Error('网络错误，请检查连接后重试。'); }
  let data;
  const httpError = text => Object.assign(new Error(text), { status: response.status });
  try { data = await response.json(); } catch { throw httpError('服务器响应无效，请稍后重试。'); }
  if (!response.ok) throw httpError(errors[data?.error] || '请求失败，请稍后重试。');
  return data;
}
const auth = key => ({ Authorization: `Bearer ${key}` });
const json = { 'Content-Type': 'application/json' };
const message = (id, text) => { $(id).textContent = text; };

if (location.pathname === '/teacher') {
  $('teacher').hidden = false;
  let key = '', rows = [], selected = new Set(), busy = false, session = 0, managed = false;
  const stateText = {verified:'凭证在线（签发节点）',unseen:'签发节点未见连接',unconfirmed:'地址可见，身份未核实',conflict:'节点或地址不一致',unbound:'未绑定设备',unknown:'状态未知'};
  let presence = {}, expiry, attempt = 0, dialogUntil = 0, assistTarget = null;
  const dialog = $('assist-dialog');
  const sameTarget = (a, b) => a.ticket === b.ticket && a.student === b.student && a.desk === b.desk && a.connect_uri === b.connect_uri;
  function dismiss() {
    ++attempt; assistTarget = null; dialogUntil = 0; $('assist-open').removeAttribute('href');
    if (dialog.open) dialog.close(); message('assist-target','');
  }
  $('assist-open').onclick = event => {
    if (!key || !dialog.open || Date.now() >= dialogUntil) event.preventDefault();
    setTimeout(dismiss, 0);
  };
  function updatePresence() {
    document.querySelectorAll('[data-student]').forEach(span => {span.textContent = stateText[presence[span.dataset.student]] || stateText.unknown;});
  }
  const controls = ['refresh', 'approve', 'reject', 'select-all', 'class-filter', 'status-filter'];
  function setBusy(value) {
    busy = value;
    controls.forEach(id => { $(id).disabled = value; });
    $('login-form').querySelector('button').disabled = value;
    $('rows').querySelectorAll('input, button').forEach(input => { input.disabled = value; });
  }
  function visibleRows() {
    const cls = $('class-filter').value, status = $('status-filter').value;
    return rows.filter(row => (!cls || row.class_name === cls) && (!status || row.status === status));
  }
  function render() {
    const filtered = visibleRows();
    const visiblePending = filtered.filter(row => row.status === 'pending');
    const body = $('rows');
    body.replaceChildren();
    for (const row of filtered) {
      const tr = document.createElement('tr');
      const cell = document.createElement('td');
      if (row.status === 'pending') {
        const checkbox = document.createElement('input');
        checkbox.type = 'checkbox';
        checkbox.checked = selected.has(row.id);
        checkbox.disabled = busy;
        checkbox.setAttribute('aria-label', `选择 ${row.name ?? ''} ${row.student_no ?? ''}`);
        checkbox.addEventListener('change', () => {
          if (checkbox.checked) selected.add(row.id); else selected.delete(row.id);
          updateSelection(visiblePending);
        });
        cell.append(checkbox);
      } else cell.textContent = '—';
      tr.append(cell);
      for (const value of [row.name, row.class_name, row.student_no, statusText(row.status), row.applied_at, row.reviewed_at]) {
        const td = document.createElement('td');
        td.textContent = value == null || value === '' ? '—' : String(value);
        tr.append(td);
      }
      if (managed) {
        const td = document.createElement('td');
        if (row.status === 'approved') {
          const span = document.createElement('span'); span.dataset.student = row.id;
          td.append(span, ' ');
        }
        if (row.status === 'approved' || row.status === 'revoking') {
          const button = document.createElement('button');
          button.type = 'button'; button.disabled = busy;
          button.textContent = row.status === 'revoking' ? '重试撤销' : '撤销凭证';
          button.addEventListener('click', () => revoke(row));
          td.append(button);
        } else td.textContent = '—';
        tr.append(td);
      }
      body.append(tr);
    }
    updatePresence(); $('credential-heading').hidden = !managed;
    $('empty').hidden = filtered.length > 0;
    updateSelection(visiblePending);
  }
  function updateSelection(visiblePending) {
    const count = visiblePending.filter(row => selected.has(row.id)).length;
    $('select-all').checked = visiblePending.length > 0 && count === visiblePending.length;
    $('select-all').indeterminate = count > 0 && count < visiblePending.length;
    $('select-all').disabled = busy || visiblePending.length === 0;
    $('selection-count').textContent = `已选择 ${selected.size} 项（每批最多 200 项）`;
  }
  let queueVersion = 0;
  function forgetQueue(note) {
    presence = {}; updatePresence(); dismiss(); $('hands').replaceChildren(); message('queue-notice',note);
  }
  async function verifyHand(hand) {
    dismiss(); assistTarget = hand;
    const check = attempt, current = session, until = Date.now() + 8000;
    try {
      const data = await request('/api/queue',{headers:auth(key),signal:AbortSignal.timeout(8000)});
      if (check !== attempt || current !== session) return;
      const fresh = data.rows.find(row => sameTarget(row, hand));
      if (!fresh?.connect_uri || Date.now() >= until) throw Error('设备状态已变化，请刷新后重试。');
      dialogUntil = until;
      message('assist-target',`${hand.name}（学号 ${hand.student_no}）· 课程地址 ${hand.desk}。请先与学生核对。`);
      $('assist-open').href = fresh.connect_uri; dialog.showModal();
      setTimeout(() => {if(check === attempt) dismiss();}, until - Date.now());
    } catch(err) {
      if(check === attempt && current === session) {
        message('teacher-message','无法核实协助目标：'+err.message); forgetQueue(err.message); await loadQueue();
      }
    }
  }
  async function loadQueue() {
    if (!key || $('review-panel').hidden) return;
    const version = ++queueVersion, current = session, until = Date.now() + 8000;
    try {
      const data = await request('/api/queue', {headers:auth(key),signal:AbortSignal.timeout(8000)});
      if (current !== session || version !== queueVersion) return;
      clearTimeout(expiry);
      if (managed) {
        if (Date.now() >= until) throw Error('设备快照已过期。');
        presence = data.presence || {}; updatePresence();
        // Invalidate both pending checks and visible dialogs when the queue no longer confirms the target.
        if (assistTarget && !data.rows.some(h => sameTarget(h, assistTarget))) dismiss();
        expiry = setTimeout(() => forgetQueue('设备快照已过期，正在等待更新。'), until - Date.now());
      }
      $('hands').replaceChildren();
      for (const hand of data.rows) {
        const li = document.createElement('li'), finish = document.createElement('button');
        const label = hand.desk.includes('.') ? '课程虚拟 IP' : 'RustDesk ID（非局域网验证）';
        li.textContent = `${hand.name} · ${hand.class_name} · ${hand.student_no} · ${label}：${hand.desk} `;
        if (managed) li.append(`${stateText[presence[hand.student]] || stateText.unknown} `);
        if (managed && hand.connect_uri) {
          const verify = document.createElement('button'); verify.textContent = '核实并请求协助';
          verify.onclick = () => verifyHand(hand); li.append(verify, ' ');
        } else if (hand.connect_uri) {
          const link = document.createElement('a');
          link.href = hand.connect_uri;
          link.textContent = '请求远程协助';
          link.addEventListener('click', event => {
            if (!window.confirm(`向 ${hand.name}（学号 ${hand.student_no}，${label} ${hand.desk}）请求协助？`)) event.preventDefault();
          });
          li.append(link, ' ');
        }
        finish.textContent = '结束求助';
        finish.onclick = async () => {
          finish.disabled = true;
          try { await request('/api/finish',{method:'POST',headers:{...json,...auth(key)},body:JSON.stringify({ticket:hand.ticket})}); }
          catch(err) { if(current===session) message('teacher-message',err.message); }
          if(current===session) await loadQueue();
        };
        li.append(finish); $('hands').append(li);
      }
      message('queue-notice',data.rows.length ? `${data.rows.length} 人正在求助` : '目前没有人举手');
    } catch(err) { if(current===session && version===queueVersion) { forgetQueue(err.message); } }
  }
  async function poll() { try {await loadQueue();} finally {setTimeout(poll,4000);} }
  setTimeout(poll,4000);
  async function load(current) {
    const data = await request('/api/requests', { headers: auth(key) });
    if (current !== session) return;
    rows = Array.isArray(data.rows) ? data.rows : [];
    managed = data.managed === true;
    const classes = [...new Set(rows.map(row => row.class_name))].sort();
    const filter = $('class-filter'), previous = filter.value;
    filter.replaceChildren(new Option('全部班级', ''), ...classes.map(cls => new Option(cls, cls)));
    if (classes.includes(previous)) filter.value = previous;
    render();
  }
  async function revoke(row) {
    if (busy || !key || !managed || !Number.isSafeInteger(row.id)) return;
    const current = session;
    if (!window.confirm(`撤销 ${row.name ?? ''}（申请编号 ${row.id}）的个人凭证？这会禁止再次激活；已建立的远程协助请先在 RustDesk 中断开。`)) return;
    if (current !== session || !key) return;
    setBusy(true); message('teacher-message', '正在撤销凭证…');
    let result;
    try {
      const data = await request('/api/revoke', { method: 'POST', headers: { ...auth(key), ...json }, body: JSON.stringify({ id: row.id }) });
      result = (data.already_revoked ? '该申请已有撤权记录，本次未重新核查签发器。' : '已禁止激活，签发端撤销完成。其他节点仍需同步；') + '请在课程资源端确认旧连接和重连均无法访问。';
    } catch (err) { result = err.message || '撤销失败，请重试。'; }
    if (current !== session) return;
    selected.clear();
    try { await load(current); }
    catch { if (current === session) { rows = []; managed = false; result += ' 列表刷新失败，请手动刷新。'; } }
    if (current === session) { setBusy(false); render(); message('teacher-message', result); }
  }
  async function refresh() {
    if (busy || !key) return;
    const current = session;
    selected.clear(); setBusy(true); render();
    try { await load(current); if (current === session) message('teacher-message', '已刷新申请列表。'); }
    catch (err) { if (current === session) { rows = []; render(); message('teacher-message', err.message || '网络错误，请重试。'); } }
    finally { if (current === session) { setBusy(false); render(); } }
  }
  $('login-form').addEventListener('submit', async event => {
    event.preventDefault();
    if (busy) return;
    key = $('teacher-key').value;
    $('teacher-key').value = '';
    const current = ++session;
    setBusy(true); message('teacher-message', '正在加载…');
    try {
      await load(current);
      if (current !== session) return;
      $('login-form').hidden = true; $('review-panel').hidden = false; await loadQueue(); if (current !== session) return;
      message('teacher-message', '已加载申请列表。');
    } catch (err) {
      if (current === session) { key = ''; rows = []; message('teacher-message', err.message || '网络错误，请重试。'); }
    } finally { if (current === session) { setBusy(false); render(); } }
  });
  $('logout').addEventListener('click', () => {
    clearTimeout(expiry); presence = {}; dismiss();
    ++session; key = ''; rows = []; managed = false; selected.clear(); $('hands').replaceChildren(); message('queue-notice','');
    $('teacher-key').value = ''; $('class-filter').replaceChildren(new Option('全部班级', '')); $('status-filter').value = '';
    $('login-form').reset(); $('login-form').hidden = false; $('review-panel').hidden = true;
    setBusy(false); render(); message('teacher-message', '已退出并清除本页数据。');
  });
  $('refresh').addEventListener('click', () => { refresh(); loadQueue(); });
  for (const id of ['class-filter', 'status-filter']) $(id).addEventListener('input', () => { selected.clear(); render(); });
  $('select-all').addEventListener('change', () => {
    const checked = $('select-all').checked;
    visibleRows().filter(row => row.status === 'pending').forEach(row => {
      if (checked) selected.add(row.id); else selected.delete(row.id);
    });
    render();
  });
  async function review(decision) {
    if (busy || !key) return;
    if (!selected.size) { message('teacher-message', '请先选择待审核申请。'); return; }
    if (selected.size > 200) { message('teacher-message', '每批最多审核 200 项，请减少选择。'); return; }
    const batch = visibleRows().filter(row => row.status === 'pending' && selected.has(row.id));
    if (batch.length !== selected.size) { message('teacher-message', '选择已变化，请刷新后重选。'); return; }
    const ids = batch.map(row => row.id), classes = new Set(batch.map(row => row.class_name));
    if (classes.size > 1 && !window.confirm(`即将跨 ${classes.size} 个班级${decision === 'approved' ? '通过' : '拒绝'} ${ids.length} 项申请。确定继续？`)) return;
    const class_name = classes.size === 1 ? batch[0].class_name : null;
    const current = session;
    setBusy(true); message('teacher-message', '正在提交审核…');
    let result;
    try {
      const data = await request('/api/review', { method: 'POST', headers: { ...auth(key), ...json }, body: JSON.stringify({ ids, decision, class_name }) });
      result = `审核完成，更新了 ${data.updated} 项。`;
    } catch (err) { result = err.message || '网络错误，请重试。'; }
    if (current !== session) return;
    selected.clear();
    try { await load(current); }
    catch { if (current === session) { rows = []; result += ' 列表刷新失败，请手动刷新。'; } }
    if (current === session) { setBusy(false); render(); message('teacher-message', result); }
  }
  $('approve').addEventListener('click', () => review('approved'));
  $('reject').addEventListener('click', () => review('rejected'));
} else {
  $('student').hidden = false;
  const retrySlot = 'course-assistant-application-retry';
  let course = '', applying = false, checking = false, managed = false;
  let receiptVersion = 0, approvedReceipt = '', downloading = false, watch, handBusy = false, revision = 0;
  function resetBundle() {
    clearTimeout(watch); ++receiptVersion; approvedReceipt = ''; $('bundle-panel').hidden = true;
  }
  function schedule(receipt) {
    clearTimeout(watch);
    const version = receiptVersion;
    watch = setTimeout(() => { if (current(receipt, version)) syncStatus(receipt, false); }, 4000);
  }
  function current(receipt, version) { return receiptVersion === version && receipt === $('receipt').value.trim(); }
  function showBundle() { $('bundle-panel').hidden = !(managed && approvedReceipt); }
  try { $('receipt').value = localStorage.getItem('course-assistant-receipt') || ''; } catch { message('student-message', '无法读取本地存储，请手动保管回执。'); }
  request('/api/course').then(data => {
    course = data.course;
    managed = data.managed === true; showBundle();
    $('desk-field').hidden = managed; $('managed-help').hidden = !managed;
    $('course').textContent = course || '未设置';
  }).catch(err => { $('course').textContent = '加载失败'; message('student-message', err.message || '网络错误，请刷新页面。'); });
  $('apply-form').addEventListener('submit', async event => {
    event.preventDefault();
    if (applying) return;
    if (!course) { message('student-message', '课程尚未加载，请刷新页面重试。'); return; }
    applying = true;
    const version = receiptVersion;
    const button = event.currentTarget.querySelector('button'); button.disabled = true;
    const form = new FormData(event.currentTarget);
    try {
      let key;
      try {
        key = sessionStorage.getItem(retrySlot) || crypto.randomUUID();
        sessionStorage.setItem(retrySlot, key); // Save before sending; never store the form or retry by student number.
      } catch { throw Error('未发送申请：请使用 HTTPS 或本机课堂地址，并允许标签页存储。'); }
      const data = await request('/api/apply-once', { method: 'POST', headers: { ...json, ...auth(key) }, signal: AbortSignal.timeout(12000), body: JSON.stringify({ course, name: form.get('name').trim(), class_name: form.get('class_name').trim(), student_no: form.get('student_no').trim() }) });
      if (version!==receiptVersion) return;
      resetHand(); resetBundle(); $('receipt').value = data.receipt;
      schedule(data.receipt);
      let note = '';
      try { localStorage.setItem('course-assistant-receipt', data.receipt); sessionStorage.removeItem(retrySlot); }
      catch { note = ' 请自行复制回执，并在离开时点击忘记回执。'; }
      message('student-message', `申请已提交，状态：${statusText(data.status)}。请保管上方回执。${note}`);
    } catch (err) { if (version===receiptVersion) message('student-message', `${err.message} 未收到回执时，请在原标签页用原申请信息重试。`); }
    finally { applying = false; button.disabled = false; }
  });
  let ticket = null, owner = '';
  function handState(t) { ticket=t; $('raise').hidden=Boolean(t); $('cancel-hand').hidden=!t; $('desk').disabled=Boolean(t); }
  function resetHand() { owner=''; handState(null); $('desk').value=''; $('help-panel').hidden=true; }
  $('receipt').addEventListener('input', () => { resetHand(); resetBundle(); });
  $('download-bundle').addEventListener('click', async () => {
    const receipt = approvedReceipt, version = receiptVersion;
    if (downloading || !managed || !receipt || receipt !== $('receipt').value.trim()) return;
    downloading = true; $('download-bundle').disabled = true;
    try {
      const config = await request('/api/bundle', { method: 'POST', headers: { ...auth(receipt), ...json }, body: '{}' });
      if (version !== receiptVersion || receipt !== $('receipt').value.trim()) return;
      const url = URL.createObjectURL(new Blob([JSON.stringify(config, null, 2)], { type: 'application/json' }));
      try {
        const link = document.createElement('a');
        link.href = url; link.download = 'course.json';
        document.body.append(link); link.click(); link.remove();
      } finally { URL.revokeObjectURL(url); }
      message('student-message', '个人 course.json 已下载，请勿分享。Windows 放在 join.exe 旁；受管 Mac 请现场管理员预装。');
    } catch (err) {
      if (version === receiptVersion) message('student-message', err.message || '下载失败，请重试。');
    } finally { downloading = false; $('download-bundle').disabled = false; }
  });
  for (const id of ['raise','cancel-hand']) $(id).onclick=async () => {
    const receipt=owner; if (!receipt || receipt !== $('receipt').value.trim()) return;
    if (handBusy) return;
    const version=receiptVersion; ++revision; handBusy=true; $(id).disabled=true;
    const raising=id==='raise';
    try {
      const res=await request(raising?'/api/raise':'/api/cancel',{method:'POST',headers:{...json,...auth(receipt)},body:JSON.stringify(raising?(managed?{}:{desk:$('desk').value.trim()}):{ticket})});
      if(current(receipt,version) && owner===receipt){handState(res.ticket);message('student-message',raising?'已举手，等待教师联系。':'已取消举手。如已建立远程会话，请在 RustDesk 中断开。');}
    } catch(err) { if(current(receipt,version))message('student-message',err.message+(managed?' 请先在本机启动课程助手，再查询状态。':' 请重新查询状态。')); }
    finally { handBusy=false; $(id).disabled=false; }
  };
  async function syncStatus(receipt, manual) {
    if (checking || handBusy) { schedule(receipt); return; }
    checking = true;
    let version = receiptVersion;
    const before = revision;
    let again = true;
    try {
      const data = await request('/api/status', {headers:auth(receipt),signal:AbortSignal.timeout(8000)});
      if (!current(receipt,version) || before!==revision) return;
      const approved = data.status==='approved', closed = ticket && !data.ticket;
      const changed = approvedReceipt!==(approved?receipt:'') || ticket!==data.ticket;
      if (approved) {
        approvedReceipt=owner=receipt; showBundle(); handState(data.ticket); $('help-panel').hidden=false;
      } else {
        if (approvedReceipt) { resetBundle(); version=receiptVersion; } // invalidate any pending download
        resetHand(); again=['pending','revoking'].includes(data.status);
      }
      if (manual || changed || !approved) message('student-message',`申请状态：${statusText(data.status)}。${approved && closed?'本次举手已结束；网页不能确认远程会话是否断开，请检查 RustDesk。':ticket?'正在举手。':''}审批通过并不代表已获得 VPN 访问权限。`);
    } catch (err) {
      if (current(receipt,version) && before===revision) {
        resetBundle(); version=receiptVersion; resetHand();
        again = !(err.status >= 400 && err.status < 500);
        message('student-message',again?'状态未核实，正在等待自动重试。':`${err.message} 状态未核实，请重新查询。`);
      }
    } finally {
      checking=false;
      if (again && current(receipt,version)) schedule(receipt);
    }
  }
  $('status-form').addEventListener('submit', event => {
    event.preventDefault();
    const receipt=$('receipt').value.trim();
    if (receipt) syncStatus(receipt,true);
  });
  $('forget').addEventListener('click', () => {
    resetHand(); resetBundle(); $('receipt').value = '';
    $('apply-form').reset();
    let cleared = true;
    try { sessionStorage.removeItem(retrySlot); } catch { cleared = false; }
    try { localStorage.removeItem('course-assistant-receipt'); } catch { cleared = false; }
    message('student-message', cleared ? '已忘记此浏览器中保存的回执及本标签页的重试密钥。' : '未能清除全部记录，请在浏览器设置中清除本网站数据。');
  });
}
