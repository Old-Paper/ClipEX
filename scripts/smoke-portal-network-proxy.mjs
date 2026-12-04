// 职责：为公网桌面验收提供单用途本机 HTTPS CONNECT 夹具，不终止 TLS。
// 输入：隔离临时根；唯一转发目的地固定为 www.baidu.com:443。
// 输出：本机就绪端口、允许/拒绝计数和真正上游双向流量；不记录负载。
import { appendFileSync, existsSync, realpathSync, writeFileSync } from 'node:fs';
import { connect, createServer, BlockList } from 'node:net';
import { lookup } from 'node:dns/promises';
import { tmpdir } from 'node:os';
import { basename, dirname, join } from 'node:path';

const host = 'www.baidu.com';
const [rawRoot, mode] = process.argv.slice(2);
const root = realpathSync(rawRoot);
if (dirname(root).toLowerCase() !== realpathSync(tmpdir()).toLowerCase()
  || !/^clipex-step11a-[a-f0-9]{32}$/.test(basename(root))) throw Error('isolated root required');
const ready = join(root, 'proxy-port');
const journal = join(root, 'proxy-events.jsonl');
if (existsSync(ready) || existsSync(journal)) throw Error('fresh proxy fixtures required');

const addresses = await lookup(host, { all: true, family: 4 });
const blocked = new BlockList();
for (const [network, prefix] of [
  ['0.0.0.0', 8], ['10.0.0.0', 8], ['100.64.0.0', 10], ['127.0.0.0', 8],
  ['169.254.0.0', 16], ['172.16.0.0', 12], ['192.0.0.0', 24], ['192.0.2.0', 24],
  ['192.88.99.0', 24], ['192.168.0.0', 16], ['198.18.0.0', 15], ['198.51.100.0', 24],
  ['203.0.113.0', 24], ['224.0.0.0', 3],
]) blocked.addSubnet(network, prefix);
if (!addresses.length || addresses.some(({ address }) => blocked.check(address))) {
  throw Error('fixture DNS must produce only public IPv4');
}
const ips = [...new Set(addresses.map(({ address }) => address))];
if (mode === '--resolve-only') { console.log(ips.join(' ')); process.exit(0); }
if (mode) throw Error('unexpected arguments');

let count = 0;
let active = 0;
const report = (event) => appendFileSync(journal, `${JSON.stringify(event)}\n`);
const server = createServer((client) => {
  if (active >= 16 || ++count > 256) { client.destroy(); return; }
  active++;
  const id = count;
  let header = Buffer.alloc(0);
  let upstream;
  let allowed = false;
  let rejected = false;
  let up = 0;
  let down = 0;
  client.setTimeout(20000);
  client.once('timeout', () => client.destroy());
  client.on('error', () => client.destroy());
  client.once('close', () => {
    active--;
    upstream?.destroy();
    if (allowed) report({ kind: 'tunnel_close', id, up, down });
  });
  function reject(control = false) {
    if (!rejected) report({ kind: 'denied', id, control });
    rejected = true;
    client.end('HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n');
  }
  function route(chunk) {
    header = Buffer.concat([header, chunk]);
    const end = header.indexOf('\r\n\r\n');
    if ((end < 0 && header.length > 8192) || end > 8192) {
      client.off('data', route); reject(); return;
    }
    if (end < 0) return;
    client.off('data', route);
    const first = header.subarray(0, header.indexOf('\r\n')).toString('ascii');
    if (first !== `CONNECT ${host}:443 HTTP/1.1` && first !== `CONNECT ${host}:443 HTTP/1.0`) {
      reject(first === 'CONNECT example.com:443 HTTP/1.1' || first === 'CONNECT example.com:443 HTTP/1.0');
      return;
    }
    client.pause();
    const tail = header.subarray(end + 4);
    header = Buffer.alloc(0);
    const ip = ips[(id - 1) % ips.length];
    upstream = connect({ host: ip, port: 443, family: 4 });
    upstream.setTimeout(18000);
    upstream.once('timeout', () => client.destroy());
    upstream.on('error', () => {
      if (!allowed && !client.destroyed) client.end('HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n');
      else client.destroy();
    });
    upstream.once('connect', () => {
      allowed = true;
      report({ kind: 'upstream_connected', id, target: `${host}:443`, ip });
      client.write('HTTP/1.1 200 Connection Established\r\n\r\n');
      if (tail.length) { up += tail.length; upstream.write(tail); }
      client.on('data', (payload) => { up += payload.length; });
      let recorded = false;
      upstream.on('data', (payload) => {
        down += payload.length;
        if (!recorded && up > 0 && down >= 1024) {
          recorded = true;
          report({ kind: 'tls_bytes', id, up, down });
        }
        if (up + down > 4 * 1024 * 1024) client.destroy();
      });
      client.pipe(upstream);
      upstream.pipe(client);
      client.resume();
    });
  }
  client.on('data', route);
});
server.listen({ host: '127.0.0.1', port: 0, exclusive: true }, () => {
  writeFileSync(ready, `${server.address().port}\n`, { flag: 'wx' });
});
