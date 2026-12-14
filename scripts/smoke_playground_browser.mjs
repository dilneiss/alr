// Optional real-browser smoke test. Uses Node 24's built-in WebSocket and a
// locally installed Chromium browser, so no package installation is required.
// Serves the exact embedded HTML and repository assets on a private localhost
// port; API responses are test fixtures unless ALR_TEST_GAME_API points to
// the isolated Rust integration server.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { createServer } from 'node:http';
import { existsSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve, join, extname, sep } from 'node:path';
import { fileURLToPath } from 'node:url';
import { setTimeout as delay } from 'node:timers/promises';

const root = fileURLToPath(new URL('..', import.meta.url));
const source = readFileSync(join(root, 'crates/alr-cli/src/playground_server.rs'), 'utf8');
const start = source.indexOf('r#####"<!DOCTYPE html>', source.indexOf('pub fn render_playground_html()')) + 7;
const end = source.indexOf('"#####', start);
assert.ok(start > 7 && end > start);
const page = source.slice(start, end).replaceAll('__ALR_VERSION__', 'test').replaceAll('__ALR_BUILD_DATE__', 'test');
const browserPath = [
    process.env.CHROME_PATH,
    'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe',
    'C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe',
    '/usr/bin/chromium', '/usr/bin/google-chrome',
].find(path => path && existsSync(path));
assert.ok(browserPath, 'Set CHROME_PATH to an installed Chromium browser');
const profile = mkdtempSync(join(tmpdir(), 'alr-playground-smoke-'));
const types = { '.js': 'application/javascript', '.json': 'application/json', '.css': 'text/css', '.png': 'image/png', '.webp': 'image/webp', '.svg': 'image/svg+xml' };
const staticRoot = resolve(root, 'static');
const server = createServer(async (req, res) => {
    const path = new URL(req.url, 'http://127.0.0.1').pathname;
    if (path === '/') {
        res.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8' });
        return res.end(page);
    }
    if (path.startsWith('/static/')) {
        const file = resolve(root, '.' + path);
        if (file.startsWith(staticRoot + sep) && existsSync(file)) {
            res.writeHead(200, { 'Content-Type': types[extname(file)] || 'application/octet-stream' });
            return res.end(readFileSync(file));
        }
    }
    if (process.env.ALR_TEST_GAME_API && /^\/api\/v1\/games\/[a-z]+\/step$/.test(path) && req.method === 'POST') {
        try {
            const chunks = [];
            for await (const chunk of req) chunks.push(chunk);
            const upstream = await fetch(process.env.ALR_TEST_GAME_API + path, {
                method: 'POST', headers: {'Content-Type':'application/json'}, body: Buffer.concat(chunks),
            });
            res.writeHead(upstream.status, {'Content-Type':'application/json'});
            return res.end(await upstream.text());
        } catch {
            res.writeHead(502, {'Content-Type':'application/json'});
            return res.end('{"error":"Test game API unavailable"}');
        }
    }
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end('{}');
});
await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
const address = `http://127.0.0.1:${server.address().port}`;
const browser = spawn(browserPath, [
    '--headless=new', '--disable-background-networking', '--disable-extensions',
    '--no-first-run', '--no-default-browser-check', '--remote-debugging-port=0',
    '--enable-unsafe-swiftshader', '--use-angle=swiftshader',
    '--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1',
    `--user-data-dir=${profile}`, '--window-size=1440,1000', 'about:blank',
], { stdio: 'ignore', windowsHide: true });
let socket;
try {
    const activePort = join(profile, 'DevToolsActivePort');
    for (let i = 0; i < 100 && !existsSync(activePort); i++) await delay(100);
    assert.ok(existsSync(activePort), 'Chromium did not start');
    const port = readFileSync(activePort, 'utf8').split(/\r?\n/)[0];
    const targets = await fetch(`http://127.0.0.1:${port}/json/list`).then(r => r.json());
    const target = targets.find(t => t.type === 'page');
    assert.ok(target);
    socket = new WebSocket(target.webSocketDebuggerUrl);
    await new Promise((resolve, reject) => { socket.addEventListener('open', resolve, {once:true}); socket.addEventListener('error', reject, {once:true}); });
    let id = 0;
    const requests = new Map();
    const errors = [];
    socket.addEventListener('message', e => {
        const msg = JSON.parse(e.data);
        if (msg.method === 'Runtime.exceptionThrown') errors.push(msg.params.exceptionDetails.text + ': ' + (msg.params.exceptionDetails.exception?.description || ''));
        const request = requests.get(msg.id);
        if (request) {
            requests.delete(msg.id);
            if (msg.error) request.reject(new Error(msg.error.message));
            else request.resolve(msg.result);
        }
    });
    function cdp(method, params = {}) {
        return new Promise((resolve, reject) => {
            const key = ++id;
            requests.set(key, {resolve, reject});
            socket.send(JSON.stringify({id:key, method, params}));
        });
    }
    async function evaluate(expression) {
        const result = await cdp('Runtime.evaluate', {expression, returnByValue:true, awaitPromise:true});
        if (result.exceptionDetails) throw new Error(result.exceptionDetails.exception?.description || result.exceptionDetails.text);
        return result.result.value;
    }
    await cdp('Runtime.enable');
    await cdp('Page.enable');
    const live = process.env.ALR_TEST_PLAYGROUND;
    if (live) {
        assert.match(live, /^http:\/\/127\.0\.0\.1:\d+$/);
        await cdp('Page.navigate', {url: live + '/login'});
        for (let i = 0; i < 100; i++) {
            if (await evaluate('location.pathname === "/login" && document.readyState === "complete"')) break;
            await delay(100);
        }
        const password = process.env.ALR_TEST_PASSWORD;
        assert.ok(password);
        assert.equal(await evaluate(`fetch('/api/auth/login', {method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({password:${JSON.stringify(password)}})}).then(r=>r.status)`), 200);
    }
    await cdp('Page.navigate', {url:(live || address) + '/?lang=pt'});
    for (let i = 0; i < 100; i++) {
        if (await evaluate('Boolean(window.AlrI18n?.isReady() && window.switchGame)')) break;
        await delay(100);
    }
    assert.equal(await evaluate('window.AlrI18n.getLanguage()'), 'en');
    if (live) {
        const views = await evaluate(`Array.from(document.querySelectorAll('.view-section[id^="view-"]'), el => el.id.slice(5))`);
        assert.ok(views.length >= 25);
        for (const view of views) {
            const visible = await evaluate(`(async () => {
                const view = ${JSON.stringify(view)};
                const item = Object.values(MENU_CATEGORIES).flatMap(c => c.items).find(it => it.view === view);
                activateSubmenuItem(item || {view});
                await new Promise(resolve => setTimeout(resolve, 180));
                const el = document.getElementById('view-' + view);
                return el.classList.contains('active') && el.getBoundingClientRect().width > 0 &&
                    el.innerText.trim().length > 0;
            })()`);
            assert.ok(visible, 'Hidden or blank view: ' + view);
        }
        console.log('Live authenticated views:', views.length, views.join(', '));
        assert.deepEqual(errors, [], 'Browser exceptions during navigation');
        await evaluate("activateSubmenuItem({view:'games'})");
    }
    assert.equal(await evaluate('document.documentElement.lang'), 'en');
    assert.equal(await evaluate('document.querySelectorAll("#alr-lang-switch,.btn-speed-pill,.speed-control-group").length'), 0);
    assert.equal(await evaluate('localStorage.setItem("alr_lang", "pt"); AlrI18n.setLanguage("pt"); AlrI18n.getLanguage()'), 'en');
    if (process.env.ALR_AUDIT_UI === '1') {
        const leftovers = await evaluate(`(() => {
            const skip = 'script,style,pre,code,textarea,[data-i18n-skip],.cli-code-block,.code-block,.json-view,.mono';
            const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
            const result = new Set();
            for(let n=walker.nextNode();n;n=walker.nextNode()){
                if(n.parentElement?.closest(skip))continue;
                const value=n.nodeValue.replace(/\\s+/g,' ').trim();
                if(/[ãõçáéíóúâêôà]/i.test(value))result.add(value);
            }
            return [...result];
        })()`);
        console.log('Remaining accented static UI candidates:', JSON.stringify(leftovers, null, 2));
    }
    await evaluate('selectCategory("games")');
    for (const game of ['snake','dino','pong','cards','bomberman','fps','worms','tetris']) {
        const state = await evaluate(`(() => {
            switchGame('${game}');
            return {
                title: telGameTitle.textContent,
                controls: telGameControls.innerText,
                score: telGameScore.textContent,
                finished: gameFinished,
                webgl: '${game}' !== 'fps' || Boolean(threeRenderer && threeRenderer.getContext()),
            };
        })()`);
        assert.ok(state.title && state.controls && state.score, JSON.stringify(state));
        assert.equal(state.finished, false, game);
        assert.equal(state.webgl, true, 'FPS WebGL context');
        assert.doesNotMatch([state.title, state.controls, state.score].join(' '), /[ãõçáéíóúâêôà]|\b(?:Jogador|Inimigo|Fichas|Mão|Espaço|aguardando)\b/i);
        console.log(`Browser rendered ${game}: ${state.title}`);
    }
    if (process.env.ALR_TEST_GAME_API) {
        const fps = await evaluate(`(async () => {
            switchGame('fps');
            gameMode = 'ai';
            let rngState = 42;
            const originalRandom = Math.random;
            Math.random = () => { rngState = (Math.imul(rngState,1664525)+1013904223)>>>0; return rngState/4294967296; };
            try {
                for(let i=0;i<180 && !gameFinished;i++){
                    await gameLoopTick();
                    if(telGameShield.textContent.includes('engine unavailable')) throw Error(telGameShield.textContent);
                }
                return {ticks:gameSteps,kills:threeKills,ammo:threeAmmo,finished:gameFinished,result:gameResultBanner.textContent};
            } finally { Math.random = originalRandom; }
        })()`);
        console.log('Live FPS WebGL:', JSON.stringify(fps));
        assert.equal(fps.finished, true, 'FPS must reach a declared terminal state');
        assert.equal(fps.kills, 10, 'FPS should reach its target goal');
        assert.equal(fps.ammo, 10, 'Each target requires exactly two shots');
    }
    await evaluate('switchGame("pong"); gameMode="human"; for(let i=0;i<7;i++){pongBall={x:561,y:10,vx:8,vy:0};updatePong();} drawGameFrame();');
    assert.match(await evaluate('gameResultBanner.innerText'), /Blue wins.*7:0/);
    assert.equal(await evaluate('gameResultBanner.hidden'), false);
    assert.equal(await evaluate('gameRunning'), false);
    // Confirm the final scoreboard survives longer than the former auto-reset.
    await delay(1800);
    assert.equal(await evaluate('pongScoreL'), 7);
    await evaluate('switchGame("snake")');
    assert.equal(await evaluate('gameResultBanner.hidden'), true);
    assert.equal(await evaluate('gameScore'), 0);
    const unexpected = errors.filter(s => /ReferenceError|SyntaxError|TypeError/.test(s) && !/fetch|undefined.*(catalog|models)/i.test(s));
    assert.deepEqual(unexpected, [], 'Unexpected browser exceptions');
    console.log('Browser smoke passed: 8 games, English-only controls, real WebGL, retained Pong final score.');
} finally {
    socket?.close();
    browser.kill();
    server.close();
    await delay(750);
    // This is the unique test-owned profile, not the user's browser profile.
    try { rmSync(profile, {recursive:true, force:true, maxRetries:3, retryDelay:250}); } catch {}
}
