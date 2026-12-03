// 职责：提供完全本地的动态 Pixabay 音效、音乐和纯文本证书样本。
// 输入：隔离根下三份不同音调的合成 MP3；页面路径固定，端口由操作系统分配。
// 输出：回环源、收到的请求、可关闭服务和供归档核对的样本数据。
import { createServer } from 'node:http';
import { readFile } from 'node:fs/promises';
import { join } from 'node:path';
import { listen } from './smoke-step12d-mock.mjs';

function sample(id, path, title, author, authorId, tags) {
  return { id, path, title, author, authorPath: `/users/${author}-${authorId}/`, tags,
    certPath: `/license/certificate/${id}`, certFilename: `pixabay-license-certificate-${id}.txt`,
    certificate: `\uFEFFPIXABAY LICENSE CERTIFICATE\r\n\r\nAudio File ID:\r\n${id}\r\n\r\n` +
      `Licensor's Username:\r\n${author}\r\nAudio File Title:\r\n${title}\r\n` };
}
export const sfx = sample('642017', '/zh/sound-effects/demo-whoosh-642017/',
  'Demo Whoosh', 'demoartist', '15567001', ['horror', 'thriller']);
export const music = sample('778899', '/zh/music/demo-piano-778899/',
  'Demo Piano', 'pianomaker', '15567002', ['calm', 'ambient']);
export const repeatPath = `${sfx.path}?repeat=1`;
const fileNames = {
  'first-sfx': `pixabay-${sfx.id}-demo-whoosh.mp3`,
  'repeat-sfx': `pixabay-${sfx.id}-demo-whoosh-repeat.mp3`,
  'first-music': `pixabay-${music.id}-demo-piano.mp3`,
};
export const mediaPaths = Object.fromEntries(Object.entries(fileNames).map(([key, file]) => [key, `/fixture/${file}`]));
const scriptPath = '/fixture/observe.js';

const page = (sample, file, offersCertificate) => `<!doctype html>
<html lang="zh-CN"><head><meta charset="utf-8"><title>${sample.title}</title>
<meta property="og:title" content="${sample.title}"><meta name="keywords" content="${sample.tags.join(', ')}">
<link rel="icon" href="data:,"><script src="${scriptPath}" defer></script></head>
<body data-certificate-path="${offersCertificate ? sample.certPath : ''}"><main><h1>${sample.title}</h1>
<a rel="author" href="${sample.authorPath}" id="author">${sample.author}</a>
<div class="tags" data-tags>${sample.tags.map((tag) => `<a rel="tag" href="#tag-${tag}">${tag}</a>`).join(' ')}</div>
<a id="media" href="${mediaPaths[file]}" download>下载 MP3</a>
</main></body></html>`;

const script = `window.fixtureClicks = [];
window.fixtureFaults = [];
addEventListener('error', (event) => window.fixtureFaults.push(event.message));
addEventListener('unhandledrejection', (event) => window.fixtureFaults.push(String(event.reason)));
addEventListener('securitypolicyviolation', (event) => window.fixtureFaults.push(event.violatedDirective));
addEventListener('click', (event) => {
  window.fixtureClicks.push([event.target.id, event.isTrusted]);
  const { certificatePath } = document.body.dataset;
  if (event.target.id !== 'media' || !certificatePath || window.fixtureMediaClickTime !== undefined) return;
  const endpoint = new URL(certificatePath, location.origin);
  if (endpoint.origin !== location.origin || endpoint.href !== location.origin + certificatePath ||
      !new RegExp('^/license/certificate/[0-9]+$').test(certificatePath)) throw new Error('Invalid fixture certificate endpoint');
  window.fixtureMediaClickTime = performance.now();
  setTimeout(() => {
    const button = document.createElement('button');
    button.id = 'license-certificate';
    button.type = 'button';
    button.setAttribute('data-testid', 'license-certificate');
    button.setAttribute('data-href', endpoint.href);
    button.textContent = 'Download Certificate';
    button.addEventListener('click', () => location.assign(endpoint.href));
    document.querySelector('main').append(button);
    window.fixtureCertificateShownTime = performance.now();
  }, 300);
});`;

function respond(res, type, body, filename) {
  if (filename) res.setHeader('Content-Disposition', `attachment; filename="${filename}"`);
  res.writeHead(200, { 'Content-Type': type, 'Content-Length': Buffer.byteLength(body) });
  res.end(body);
}

export async function mock(root) {
  const media = Object.fromEntries(await Promise.all(Object.keys(fileNames).map(async (key) =>
    [key, await readFile(join(root, `${key}.mp3`))])));
  const replies = [];
  const server = createServer((req, res) => {
    res.once('finish', () => replies.push({ method: req.method, path: req.url, status: res.statusCode }));
    res.setHeader('Cache-Control', 'no-store');
    res.setHeader('X-Content-Type-Options', 'nosniff');
    if (req.method === 'GET') {
      switch (req.url) {
        case sfx.path: return respond(res, 'text/html; charset=utf-8', page(sfx, 'first-sfx', true));
        case repeatPath: return respond(res, 'text/html; charset=utf-8', page(sfx, 'repeat-sfx', false));
        case music.path: return respond(res, 'text/html; charset=utf-8', page(music, 'first-music', true));
        case scriptPath: return respond(res, 'text/javascript; charset=utf-8', script);
        case sfx.certPath: return respond(res, 'text/plain; charset=utf-8', sfx.certificate, sfx.certFilename);
        case music.certPath: return respond(res, 'text/plain; charset=utf-8', music.certificate, music.certFilename);
        case '/favicon.ico': res.writeHead(204); return res.end();
        default: {
          const file = Object.keys(mediaPaths).find((key) => mediaPaths[key] === req.url);
          if (file) return respond(res, 'audio/mpeg', media[file], fileNames[file]);
        }
      }
    }
    res.writeHead(404);
    res.end();
  });
  const port = await listen(server);
  return {
    origin: `http://127.0.0.1:${port}`, port, media, replies,
    count: (path, status = 200) => replies.filter((reply) => reply.path === path && reply.status === status).length,
    close: () => new Promise((resolve) => { server.close(resolve); server.closeAllConnections(); }),
  };
}
