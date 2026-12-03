// 职责：提供含百分号路径资源、签名音频和可恢复 TCP 故障的回环素材网。
// 输入：本次测试专用的合成 MP3、可选代理模式及测试流程切换的恢复状态。
// 输出：临时端口、响应和代理/直连证据；不转发请求或访问公网。
import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { createServer as createTcpServer } from 'node:net';
import { createHash } from 'node:crypto';
import { readFile } from 'node:fs/promises';
import { join } from 'node:path';
import { listen } from './smoke-step12d-mock.mjs';

export const pagePath = '/music/hotfix%20whoosh-248192/';
export const failurePath = '/music/connection%20abort-248192/';
export const scriptPath = '/fixture/render%20proof.js';
export const imagePath = '/fixture/encoded%20image.svg';
export const signature = 'f4a6178ce29b503d'.repeat(220);
export const mediaPath = `/fixture/pixabay-248192-cinematic-whoosh.mp3?signature=${signature}`;
const visualCss = `<style>
html, body { min-height: 100%; background: #175b9d; color: white; }
html[data-visual-clicked], html[data-visual-clicked] body { background: #c33c91; }
#visual-marker { position: fixed; left: 50%; top: 50%; transform: translate(-50%,-50%);
  width: 28%; height: 24%; cursor: pointer; border: 0; background: #26dd74; }
html[data-visual-clicked] #visual-marker { background: #fca528; }
</style>`;
const page = (visual) => `<!doctype html>
<html lang="zh-CN"><head><meta charset="utf-8"><title>Hotfix Whoosh</title>
<meta property="og:title" content="Hotfix Whoosh"><meta name="author" content="Offline Fixture">
${visual ? visualCss : ''}<link rel="icon" href="data:,"><script src="${scriptPath}" defer></script></head>
<body><h1>回环素材网</h1><p id="script-proof"></p>
<img id="encoded-image" src="${imagePath}" alt="百分号路径测试">
<p><a id="media" href="${mediaPath}">下载合成 MP3</a></p>
${visual ? '<button id="visual-marker" aria-label="Offline click marker"></button>' : ''}
</body></html>`;
const script = `window.fixtureFaults = [];
window.fixtureClicks = [];
window.addEventListener('click', e => {
  window.fixtureClicks.push([e.target.id, e.isTrusted]);
  if (e.target.id === 'visual-marker' && e.isTrusted) {
    document.documentElement.toggleAttribute('data-visual-clicked');
  }
});
window.addEventListener('error', e => window.fixtureFaults.push(e.message || e.target?.id));
window.addEventListener('unhandledrejection', e => window.fixtureFaults.push(String(e.reason)));
window.addEventListener('securitypolicyviolation', e => window.fixtureFaults.push(e.violatedDirective));
document.querySelector('#script-proof').textContent = '百分号脚本已执行';`;
const image = '<svg xmlns="http://www.w3.org/2000/svg" width="37" height="23"><rect width="37" height="23" fill="#20ee67"/></svg>';

export async function allocatePorts() {
  // Keep CDP out of the OS ephemeral range: Chromium binds after we release our reservation.
  const chosen = [];
  const reserved = [];
  try {
    for (let attempt = 0; attempt < 30 && chosen.length < 2; attempt++) {
      const port = 30000 + Math.floor(Math.random() * 10000);
      if (chosen.includes(port)) continue;
      const server = createTcpServer();
      const bound = await new Promise((resolve, reject) => {
        server.once('error', (error) => error.code === 'EADDRINUSE' || error.code === 'EACCES' ? resolve(false) : reject(error));
        server.listen({ host: '127.0.0.1', port, exclusive: true }, () => resolve(true));
      });
      if (bound) { chosen.push(port); reserved.push(server); }
    }
    assert.equal(chosen.length, 2, 'could not reserve two available loopback CDP ports');
    return chosen;
  } finally {
    await Promise.all(reserved.map((server) => new Promise((resolve) => server.close(resolve))));
  }
}

const close = (server) => new Promise((resolve, reject) => {
  server.close((error) => error ? reject(error) : resolve());
  server.closeAllConnections?.();
});

export async function mock(root, { visual = false, proxy = false } = {}) {
  const mp3 = await readFile(join(root, 'fixture.mp3'));
  assert(mp3.length > 2500 && mp3.subarray(0, 3).toString('ascii') === 'ID3', 'expected an ID3-signed MP3 >2500 bytes');
  const sha256 = createHash('sha256').update(mp3).digest('hex');
  const responses = [];
  let aborting = true;
  let directConnections = 0;
  let rejectedRequests = 0;
  // This endpoint must never serve fixture bytes: a bypass cannot satisfy the test.
  const directTrap = proxy ? createTcpServer((socket) => {
    directConnections++;
    socket.on('error', () => {});
    socket.resetAndDestroy();
  }) : null;
  let origin = directTrap ? `http://127.0.0.1:${await listen(directTrap)}` : '';
  const server = createServer((req, res) => {
    let path = req.url;
    if (proxy) {
      // Preserve the request-target bytes (percent encoding and the exact signature query).
      const host = origin.slice('http://'.length);
      const target = path.startsWith(`${origin}/`) ? path.slice(origin.length) : '';
      const allowed = [pagePath, failurePath, scriptPath, imagePath, mediaPath, '/favicon.ico'];
      if (req.method !== 'GET' || req.headers.host !== host || !allowed.includes(target)) {
        rejectedRequests++;
        res.writeHead(403, { 'Connection': 'close', 'Content-Length': '0' });
        res.end();
        return;
      }
      path = target;
    }
    if (path === failurePath && aborting) {
      responses.push({ method: req.method, path, status: 'TCP_RESET' });
      req.socket.resetAndDestroy();
      return;
    }
    const send = (type, body, status = 200) => {
      res.writeHead(status, {
        'Cache-Control': 'no-store', 'X-Content-Type-Options': 'nosniff',
        'Content-Type': type, 'Content-Length': Buffer.byteLength(body),
      });
      res.on('finish', () => responses.push({ method: req.method, path, status }));
      res.end(body);
    };
    switch (path) {
      case pagePath:
      case failurePath: return send('text/html; charset=utf-8', page(visual));
      case scriptPath: return send('text/javascript; charset=utf-8', script);
      case imagePath: return send('image/svg+xml', image);
      case mediaPath:
        res.setHeader('Content-Disposition', 'attachment; filename="pixabay-248192-cinematic-whoosh.mp3"');
        return send('audio/mpeg', mp3);
      case '/favicon.ico': return send('text/plain', '', 204);
      default: return send('text/plain', 'Not found', 404);
    }
  });
  if (proxy) {
    const rejectTunnel = (_req, socket) => { rejectedRequests++; socket.destroy(); };
    server.on('connect', rejectTunnel);
    server.on('upgrade', rejectTunnel);
  }
  let port;
  try {
    port = await listen(server);
  } catch (error) {
    if (directTrap) await close(directTrap);
    throw error;
  }
  if (!proxy) origin = `http://127.0.0.1:${port}`;
  return {
    url: origin + pagePath, failUrl: origin + failurePath,
    responses, mp3, sha256, restore: () => { aborting = false; },
    proxyPort: proxy ? port : undefined,
    proxyEvidence: () => proxy ? { targetForm: 'absolute', directConnections, rejectedRequests } : undefined,
    count: (path, status) => responses.filter((response) =>
      response.method === 'GET' && response.path === path && response.status === status).length,
    close: () => Promise.all([close(server), ...(directTrap ? [close(directTrap)] : [])]),
  };
}
