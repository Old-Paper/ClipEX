// 职责：在单个 Node 进程运行真实 Pixabay 脚本及双语 DOM 回归。
// 输入：离线合成页面和 127.0.0.1 随机端口的模拟详情/证书响应。
// 输出：JSON 格式的列表、详情和限流兜底证据，供 Rust 验证归档。
import assert from 'node:assert/strict';
import { once } from 'node:events';
import { createServer } from 'node:http';
import { downloadTags } from '../../../src/portal/downloadTagDraft.ts';
import { pages } from './pixabay_fixture_pages.mjs';
import { runtime } from './pixabay_fixture_runtime.mjs';

const locales = ['en', 'zh'];
const fixtures = locales.map(pages);
const requests = [];
const handled = new Map();
const certificate = 'Pixabay Content License Certificate\nContent ID: 642079\n';
for (const sample of fixtures) {
  handled.set(sample.path('compact-777001'), (res) => res.end(sample.compact));
  handled.set(sample.path('redirect-777003'), (res) => {
    res.writeHead(302, { Location: '/must-not-follow' });
    res.end();
  });
  handled.set(sample.path('large-777004'), (res) => {
    res.write('<a href="/search/no/">no</a>');
    res.end(' '.repeat(512 * 1024));
  });
  handled.set(sample.certificatePath, (res) => {
    res.setHeader('Content-Type', 'text/plain; charset=utf-8');
    res.end(certificate);
  });
}
const server = createServer((req, res) => {
  requests.push([req.method, req.url]);
  res.setHeader('Content-Type', 'text/html; charset=utf-8');
  const handle = handled.get(req.url);
  if (handle) handle(res);
  else { res.statusCode = 404; res.end(); }
});
server.listen(0, '127.0.0.1');
await once(server, 'listening');
const origin = `http://127.0.0.1:${server.address().port}`;

function scanList(page, sample) {
  const list = runtime(sample.list, page);
  const row = list.scan('642079');
  const unrelated = list.scan('999001');
  const compact = list.scan('777001');
  assert.deepEqual(row, { tags: sample.rowTags, tag_source_url: origin + sample.path('winter-642079') });
  assert.deepEqual(unrelated, { tags: sample.crowdedTags, tag_source_url: origin + sample.path('future-999001') });
  assert.deepEqual(compact, { tags: [], tag_source_url: origin + sample.path('compact-777001') });
  assert.deepEqual(list.scan('456789'), { tags: [], tag_source_url: '' });
  assert.equal(list.calls.length, 0);
  return { row, unrelated, compact };
}

async function probeDialog(page, sample, row, locale) {
  const modal = runtime(sample.dialog, page);
  const args = { mode: 'probe', id: '642079' };
  const certUrl = origin + sample.certificatePath;
  const probe = modal.control(args);
  assert.equal(probe.author, locale === 'zh' ? '冬季作者' : 'Winter Author');
  assert.equal(probe.source_url, row.tag_source_url);
  assert.deepEqual(probe.tags, row.tags);
  assert.equal(probe.tag_source_url, row.tag_source_url);
  assert.deepEqual(probe.routes, [{ href: certUrl, dialog: true, labeled: true }]);
  assert.equal(modal.control({ ...args, page: `${page}?other` }), null);
  modal.window.top = {};
  assert.equal(modal.control(args), null);
  modal.window.top = modal.window;
  assert.equal(modal.calls.length, 0, 'Probe must not fetch a certificate');

  const link = { mode: 'link', href: certUrl, key: 'testCertificate', ms: 4000, limit: 256 * 1024, dialog: true };
  const read = { mode: 'result', key: link.key };
  assert.equal(modal.control({ ...link, dialog: false }), null, 'Certificate must be scoped to the matched dialog');
  assert.equal(modal.control(read), null);
  assert.equal(modal.control(link), true);
  await modal.complete(0, certUrl);
  assert.equal(atob(modal.control(read)), certificate);
  assert.equal(modal.control(read), null);
}

function probeChineseAuthorFallbacks(page, sample) {
  const detail = sample.path('winter-642079');
  const author = '冬季作者';
  const sameUser = `<a href="/zh/users/winterauthor/">${author}</a>`;
  const foreignUser = '<a href="http://127.0.0.1:1/zh/users/other/">外站作者</a>';
  const hiddenUser = '<div hidden><a href="/zh/users/hidden/">隐藏作者</a></div>';
  const otherUser = '<a href="/zh/users/other/">其他作者</a>';
  const cases = [
    ['<p>音乐来自 冬季作者</p>', author],
    ['<p>音效来自 冬季作者</p>', author],
    ['<p>由 冬季作者 提供</p>', author],
    ['<p>感谢 冬季作者</p>', author],
    [`<h2>Content ID</h2>${sameUser}${foreignUser}${hiddenUser}`, author],
    [`<h2>Content ID</h2>${sameUser}${otherUser}`, ''],
  ];
  for (const [body, expected] of cases) {
    const modal = runtime(`<html lang="zh"><body><section role="dialog">
      ${body}<a href="${detail}">冬季</a></section></body></html>`, page);
    const probe = modal.control({ mode: 'probe', id: '642079' });
    assert.equal(probe.author, expected, `Author resolution for ${body}`);
    assert.equal(probe.source_url, origin + detail, 'Only an identified download dialog provides metadata');
    assert.deepEqual(probe.routes, []);
    assert.equal(modal.calls.length, 0);
  }
}

async function fetchDetail(page, sample, compact, locale) {
  const list = runtime(sample.list, page);
  assert.equal(list.detail({ href: 'http://127.0.0.1:1/foreign', id: '777001', key: 'foreign' }), false);
  assert.equal(list.calls.length, 0);
  const attempt = async (href, id, key, index) => {
    const args = { href, id, key };
    assert.equal(list.detail({ ...args, read: true }), null);
    assert.equal(list.detail(args), true);
    await list.complete(index, href);
    const value = list.detail({ ...args, read: true });
    assert.equal(list.detail({ ...args, read: true }), null, 'A result must be consumed exactly once');
    return value;
  };
  const fetched = await attempt(compact.tag_source_url, '777001', 'testDetail', 0);
  assert.deepEqual(fetched, sample.fetched);
  const english = locale === 'en';
  const [, , late, noise] = sample.fetched;
  const keep = english ? 'CHRISTMAS' : '圣诞';
  const remove = english ? 'FESTIVE' : '节日';
  assert.deepEqual(downloadTags(['音乐', ...fetched.map((tag) => tag.toLowerCase())],
    ['Manual', keep], [remove, noise]), ['音乐', late, 'Manual', keep]);
  const [template] = list.document.templates;
  assert.equal(list.document.querySelector('img'), null, 'Do not insert fetched markup into the live document');
  assert.equal(template.content.querySelector('script').textContent, "fetch('/must-not-run')");
  assert.equal(template.content.querySelector('img').getAttribute('src'), '/must-not-load');
  assert.equal(await attempt(origin + sample.path('redirect-777003'), '777003', 'testRedirect', 1), null);
  assert.equal(await attempt(origin + sample.path('large-777004'), '777004', 'testSize', 2), null);
  assert.equal(list.document.templates.length, 1, 'Rejected fetches must never reach DOM parsing');
  assert.deepEqual(list.timers.map(({ delay }) => delay), [5000]);
  return fetched;
}

try {
  const results = [];
  for (const [index, sample] of fixtures.entries()) {
    const locale = locales[index];
    const page = origin + sample.listPath;
    const start = requests.length;
    const { row, unrelated, compact } = scanList(page, sample);
    const detail = runtime(sample.detail, row.tag_source_url).scan('642079');
    await probeDialog(page, sample, row, locale);
    if (locale === 'zh') probeChineseAuthorFallbacks(page, sample);
    const fetched = await fetchDetail(page, sample, compact, locale);
    assert.deepEqual(requests.slice(start), [sample.certificatePath, sample.path('compact-777001'),
      sample.path('redirect-777003'), sample.path('large-777004')].map((path) => ['GET', path]),
    'Only explicit same-origin GETs: no redirect, script execution or resource loads');
    const gets = requests.filter(([, url]) => url === sample.path('compact-777001')).length;
    results.push({ locale, page, row, unrelated, detail, compact, fetched, gets });
  }
  console.log(JSON.stringify(results));
} finally {
  server.closeAllConnections();
  await new Promise((resolve, reject) => server.close((error) => error ? reject(error) : resolve()));
}
