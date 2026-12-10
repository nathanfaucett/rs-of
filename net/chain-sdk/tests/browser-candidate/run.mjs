import { spawn, spawnSync } from 'node:child_process';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { createServer } from 'node:http';
import { setTimeout as delay } from 'node:timers/promises';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

const [playwright, chromium, relayBin, nativeBin] = process.argv.slice(2);
const { chromium: driver } = await import(pathToFileURL(resolve(playwright)).href);
const relayProcess = spawn(relayBin, [], { stdio: ['ignore', 'pipe', 'inherit'] });
let native;
let browser;
const dir = await mkdtemp('.tmp/browser-gate-');
const server = createServer(async (request, response) => {
  const url = request.url;
  if (url === '/favicon.ico') return response.writeHead(204).end();
  if (url === '/') return response.end('<!doctype html><title>Chromium Chain gate</title>');
  const file = {
    '/browser.mjs': new URL('./browser.mjs', import.meta.url),
    '/pkg/iroh_chain_wasm.js': '.tmp/browser-candidate/iroh_chain_wasm.js',
    '/pkg/iroh_chain_wasm_bg.wasm': '.tmp/browser-candidate/iroh_chain_wasm_bg.wasm',
  }[url];
  if (!file) { response.writeHead(404).end(); return; }
  response.setHeader('Content-Type', url.endsWith('.wasm') ? 'application/wasm' : 'text/javascript');
  try { response.end(await readFile(file)); } catch { response.writeHead(500).end(); }
});
try {
  let output = '';
  relayProcess.stdout.on('data', bytes => { output += bytes; });
  for (let i = 0; !output.includes('\n') && i < 100; ++i) await delay(50);
  const relay = output.trim();
  if (!/^http:\/\/127\.0\.0\.1:\d+\/$/.test(relay)) throw new Error('expected a ready local relay');
  console.log(`Relay: ${relay}`);
  const check = spawnSync(nativeBin, [
    '--ignored', '--exact', 'rendezvous::discovery_and_recovery_reconcile_sql_over_relay_only',
  ], { env: { ...process.env, CHAIN_TEST_RELAY: relay }, stdio: 'inherit', timeout: 40_000 });
  if (check.status !== 0) throw new Error('native Chain SQL relay control failed', { cause: check.error });
  const configPath = `${dir}/config.json`;
  native = spawn(nativeBin, ['--ignored', '--exact', 'browser_candidate::serve_browser_candidate_fixture', '--nocapture'], {
    env: { ...process.env, CHAIN_TEST_RELAY: relay, CHAIN_BROWSER_CONFIG: configPath },
    stdio: 'inherit',
  });
  let config;
  for (let i = 0; i < 350; ++i) {
    try { config = JSON.parse(await readFile(configPath)); break; } catch (error) {
      if (native.exitCode !== null) throw new Error('native fixture exited before readiness');
      if (error.code !== 'ENOENT' && !(error instanceof SyntaxError)) throw error;
      await delay(50);
    }
  }
  if (!config) throw new Error('native fixture not ready');
  await new Promise(ok => server.listen(0, '127.0.0.1', ok));
  browser = await driver.launch({ executablePath: chromium, headless: true });
  console.log(`Chromium: ${browser.version()}`);
  const page = await browser.newPage();
  page.on('console', message => {
    if (message.type() === 'log') console.log(message.text());
  });
  page.on('pageerror', error => console.error(error.message));
  page.on('websocket', socket => console.log(`Browser WebSocket: ${socket.url()}`));
  await page.goto(`http://127.0.0.1:${server.address().port}/`);
  const failure = await page.evaluate(async config => (await import('/browser.mjs')).probe(config), config);
  console.log(`REJECT existing Iroh WASM candidate: ${failure}`);
} finally {
  await browser?.close();
  server.close();
  native?.kill();
  relayProcess.kill();
  await rm(dir, { recursive: true, force: true });
}
