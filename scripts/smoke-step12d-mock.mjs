// 职责：提供不访问公网的回环素材网和受限浏览器网络出口。
// 输入：本次独立测试合成的 MP3、内置中文证书与页面元数据。
// 输出：临时端口、请求计数及退出时可关闭的 HTTP 服务。
import { createServer } from 'node:http';
import { readFile } from 'node:fs/promises';
import { join } from 'node:path';

export const pagePath = '/music/cinematic-whoosh-248192/';
export const mediaPath = '/fixture/pixabay-248192-cinematic-whoosh.mp3';
export const certPath = '/fixture/cinematic-whoosh-248192-license.txt';
export const silentPath = '/fixture/pixabay-248192-silent-whoosh.mp3';
export const adPath = '/__clipex_portal_mock_ad';
export const stem = 'Cinematic Whoosh';
export const author = 'Fixture Author';
export const tags = ['Whoosh', 'Cinematic', 'Transition', 'Fixture'];
const rawTags = [...tags, 'Sound Effect'];
export const certificate = 'PIXABAY LICENSE CERTIFICATE\n\nAudio File ID: 248192\n\n离线冒烟授权样本文本。\n';

const page = `<!doctype html>
<html lang="en"><head><meta charset="utf-8"><title>${stem}</title>
<meta property="og:title" content="${stem}"><meta name="author" content="${author}">
<meta name="keywords" content="${rawTags.join(', ')}"><link rel="icon" href="data:,">
</head><body>
<main><h1>${stem}</h1><span class="author" data-author="${author}" itemprop="author">${author}</span>
<div class="tags" data-tags>${rawTags.map((tag) => `<a rel="tag" href="/sound-effects/search/${encodeURIComponent(tag)}/">${tag}</a>`).join(' ')}</div>
<p><a id="media" href="${mediaPath}">Download MP3</a></p>
<p><a id="certificate" href="${certPath}">Download license certificate</a></p>
<p><a id="silent" href="${silentPath}">Download another MP3</a></p>
<a rel="license" href="#fixture-license">Pixabay Content License</a>
</main><img id="fake-sponsor" data-clipex-mock-ad alt="Mock sponsor" src="${adPath}">
<script src="/fixture/observe.js"></script></body></html>`;

export async function listen(server) {
  await new Promise((resolve, reject) => {
    server.once('error', reject);
    server.listen(0, '127.0.0.1', () => {
      server.off('error', reject);
      resolve();
    });
  });
  return server.address().port;
}

const dispose = (server) => new Promise((resolve) => {
  server.close(resolve);
  server.closeAllConnections?.();
});

export async function mock(root) {
  const mp3 = await readFile(join(root, 'fixture.mp3'));
  const silent = await readFile(join(root, 'silent.mp3'));
  const requests = new Map();
  const server = createServer((req, res) => {
    requests.set(req.url, (requests.get(req.url) ?? 0) + 1);
    res.setHeader('Cache-Control', 'no-store');
    res.setHeader('X-Content-Type-Options', 'nosniff');
    switch (req.url) {
      case pagePath:
      case `${pagePath}?step=certificate`:
      case `${pagePath}?step=silent`:
        return respond(res, 'text/html; charset=utf-8', page);
      case '/fixture/observe.js':
        return respond(res, 'text/javascript', `
          window.fixtureFaults = [];
          window.fixtureClicks = [];
          window.addEventListener('click', e => window.fixtureClicks.push([e.target.id, e.isTrusted]));
          window.addEventListener('error', e => {
            if (e instanceof ErrorEvent) window.fixtureFaults.push(e.message);
          });
          window.addEventListener('unhandledrejection', e => window.fixtureFaults.push(String(e.reason)));
          window.addEventListener('securitypolicyviolation', e => window.fixtureFaults.push(e.violatedDirective));
        `);
      case mediaPath:
      case silentPath:
        res.setHeader('Content-Disposition', `attachment; filename="${req.url.split('/').at(-1)}"`);
        return respond(res, 'audio/mpeg', req.url === silentPath ? silent : mp3);
      case certPath:
        res.setHeader('Content-Disposition', 'attachment; filename="cinematic-whoosh-248192-license.txt"');
        return respond(res, 'text/plain; charset=utf-8', certificate);
      case adPath:
        res.writeHead(204);
        return res.end();
      case '/favicon.ico':
        res.writeHead(204);
        return res.end();
      default:
        res.writeHead(404);
        return res.end();
    }
  });
  const port = await listen(server);
  return { url: `http://127.0.0.1:${port}${pagePath}`, requests, close: () => dispose(server) };
}

function respond(res, type, body) {
  res.writeHead(200, { 'Content-Type': type, 'Content-Length': Buffer.byteLength(body) });
  res.end(body);
}
