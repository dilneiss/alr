// Real-browser verification of the Kit JEV items and testable full-screen
// modal inside the ALR Playground. Uses Node 24's built-in WebSocket and a
// local Chrome/Edge browser.
// Usage: node scripts/smoke_kit_playground_browser.mjs URL PASSWORD [SCREENSHOT.png] [--full]
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';

const url = process.argv[2];
const password = process.argv[3] || '';
const extraArgs = process.argv.slice(4);
const fullSweep = extraArgs.includes('--full');
const screenshotPath = extraArgs.find((arg) => arg && !arg.startsWith('--')) || '';
assert.ok(url, 'usage: node scripts/smoke_kit_playground_browser.mjs URL PASSWORD [SCREENSHOT.png] [--full]');

const browserPath = [
    process.env.CHROME_PATH,
    'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe',
    'C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe',
    '/usr/bin/chromium',
    '/usr/bin/google-chrome',
].find((path) => path && existsSync(path));
assert.ok(browserPath, 'Set CHROME_PATH to an installed Chromium browser');

const profile = mkdtempSync(join(tmpdir(), 'alr-kit-browser-'));
const browser = spawn(browserPath, [
    '--headless=new', '--disable-background-networking', '--disable-extensions',
    '--no-first-run', '--no-default-browser-check', '--remote-debugging-port=0',
    '--enable-unsafe-swiftshader', '--use-angle=swiftshader',
    '--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1',
    `--user-data-dir=${profile}`, '--window-size=1440,1100', 'about:blank',
], { stdio: 'ignore', windowsHide: true });

let socket;
try {
    const activePort = join(profile, 'DevToolsActivePort');
    for (let i = 0; i < 100 && !existsSync(activePort); i++) await delay(100);
    assert.ok(existsSync(activePort), 'Chromium did not start');
    const port = readFileSync(activePort, 'utf8').split(/\r?\n/)[0];
    const targets = await fetch(`http://127.0.0.1:${port}/json/list`).then((r) => r.json());
    const target = targets.find((item) => item.type === 'page');
    assert.ok(target, 'No page target');
    socket = new WebSocket(target.webSocketDebuggerUrl);
    await new Promise((resolve, reject) => {
        socket.addEventListener('open', resolve, { once: true });
        socket.addEventListener('error', reject, { once: true });
    });

    let nextId = 0;
    const pending = new Map();
    const browserErrors = [];
    socket.addEventListener('message', (event) => {
        const message = JSON.parse(event.data);
        if (message.method === 'Runtime.exceptionThrown') {
            browserErrors.push(message.params.exceptionDetails.exception?.description
                || message.params.exceptionDetails.text);
        }
        if (message.method === 'Runtime.consoleAPICalled' && message.params.type === 'error') {
            browserErrors.push(message.params.args.map((arg) => arg.value ?? arg.description ?? '').join(' '));
        }
        const request = pending.get(message.id);
        if (!request) return;
        pending.delete(message.id);
        if (message.error) request.reject(new Error(message.error.message));
        else request.resolve(message.result);
    });
    const send = (method, params = {}) => new Promise((resolve, reject) => {
        const id = ++nextId;
        pending.set(id, { resolve, reject });
        socket.send(JSON.stringify({ id, method, params }));
    });
    const evaluate = async (expression) => {
        const result = await send('Runtime.evaluate', {
            expression, awaitPromise: true, returnByValue: true,
        });
        if (result.exceptionDetails) {
            throw new Error(result.exceptionDetails.exception?.description || result.exceptionDetails.text);
        }
        return result.result.value;
    };
    const waitFor = async (expression, label, timeoutMs = 30000) => {
        const deadline = Date.now() + timeoutMs;
        for (;;) {
            const value = await evaluate(expression);
            if (value) return value;
            if (Date.now() > deadline) {
                const errors = browserErrors.length ? `; browser errors: ${browserErrors.join(' | ')}` : '';
                let diag = '';
                try {
                    diag = await evaluate(`(() => {
                        const menu = window.ALR_MENU_CATEGORIES || {};
                        const keys = Object.keys(menu);
                        const counts = {};
                        for (const key of keys) counts[key] = menu[key].items.filter((it) => it.kitApp).length;
                        return JSON.stringify({ keys, counts, hasInit: typeof window.initKitEmbedded });
                    })()`);
                } catch (err) {
                    diag = String(err);
                }
                throw new Error(`Timeout waiting for ${label}${errors}; diag=${diag}`);
            }
            await delay(25);
        }
    };

    const closeModal = async () => {
        await waitFor(`document.getElementById('kjev-work-modal').hidden`, 'modal to close');
    };
    const waitWorkStopped = (appId) => waitFor(
        `fetch('/api/v1/kit/work/${encodeURIComponent(appId)}/status').then((r) => r.json()).then((d) => d.running === false)`,
        `work ${appId} stopped`,
        15000,
    );
    const openKitItem = async (appId, tab = null) => {
        const itemId = `kit_${appId}`;
        const opened = await evaluate(`(() => {
            const menu = window.ALR_MENU_CATEGORIES || {};
            for (const key of Object.keys(menu)) {
                const item = menu[key].items.find((it) => it.id === ${JSON.stringify(itemId)});
                if (!item) continue;
                window.selectCategory(key, false);
                const node = document.querySelector('.submenu-item[data-item-id=' + JSON.stringify(item.id) + ']');
                if (!node) return { ok: false, section: key };
                node.click();
                return { ok: true, section: key };
            }
            return { ok: false, section: null };
        })()`);
        assert.ok(opened.ok, `kit item ${itemId} not found in Playground sections (section=${opened.section})`);
        await waitFor(
            `!document.getElementById('kjev-work-modal').hidden && document.getElementById('kjev-work-meta').textContent.includes(${JSON.stringify(appId)})`,
            `modal for ${appId}`,
        );
        if (tab === 'test') {
            await evaluate(`document.getElementById('kjev-tab-test').click(); true`);
            await waitFor(
                `document.getElementById('kjev-tab-test').classList.contains('active') && !document.getElementById('kjev-pane-test').hidden`,
                `test tab for ${appId}`,
            );
        }
    };
    const openKitById = async (appId, tab = 'test') => {
        await evaluate(`window.openKitJevWorkById(${JSON.stringify(appId)}, ${JSON.stringify(tab)}); true`);
        await waitFor(
            `!document.getElementById('kjev-work-modal').hidden && document.getElementById('kjev-work-meta').textContent.includes(${JSON.stringify(appId)})`,
            `modal for ${appId}`,
        );
        await waitFor(
            `document.getElementById('kjev-tab-${tab}').classList.contains('active')`,
            `active ${tab} tab for ${appId}`,
        );
    };
    const waitWorkStarted = async (label) => {
        await waitFor(
            `(() => { const s = document.getElementById('kjev-work-status').textContent; return s.startsWith('Running inside') || s.startsWith('Could not start'); })()`,
            label,
            30000,
        );
        const status = await evaluate(`document.getElementById('kjev-work-status').textContent`);
        assert.ok(status.startsWith('Running inside'), `${label}: ${status}`);
        return status;
    };
    const runCase = async () => {
        await evaluate(`document.getElementById('kjev-test-run').click(); true`);
        await waitFor(
            `(() => { const s = document.getElementById('kjev-test-run-status'); return Boolean(s) && (s.textContent.startsWith('Done in') || s.textContent.startsWith('Run failed')); })()`,
            'kit run result',
            30000,
        );
        return evaluate(`document.getElementById('kjev-test-run-status').textContent`);
    };
    const runProbe = async () => {
        await waitFor(`Boolean(document.getElementById('kjev-test-probe'))`, 'gateway probe button');
        await evaluate(`document.getElementById('kjev-test-probe').click(); true`);
        await waitFor(
            `(() => { const s = document.getElementById('kjev-test-probe-status'); return Boolean(s) && (s.textContent.startsWith('Gateway ok') || s.textContent.startsWith('Gateway check failed')); })()`,
            'gateway probe result',
            30000,
        );
        const status = await evaluate(`document.getElementById('kjev-test-probe-status').textContent`);
        assert.ok(status.startsWith('Gateway ok'), `gateway probe: ${status}`);
        return status;
    };
    const runWorkApiTest = async (timeoutMs = 90000) => {
        await waitFor(`Boolean(document.getElementById('kjev-test-work-run'))`, 'work API test button');
        await evaluate(`document.getElementById('kjev-test-work-run').click(); true`);
        await waitFor(
            `(() => { const s = document.getElementById('kjev-test-work-status'); return Boolean(s) && (s.textContent.startsWith('App + ALR OK') || s.textContent.startsWith('App test failed') || s.textContent.startsWith('Not testable')); })()`,
            'work API test result',
            timeoutMs,
        );
        return evaluate(`document.getElementById('kjev-test-work-status').textContent`);
    };
    const capture = async () => {
        if (!screenshotPath) return;
        const shot = await send('Page.captureScreenshot', { format: 'png', captureBeyondViewport: true });
        writeFileSync(screenshotPath, Buffer.from(shot.data, 'base64'));
    };

    await send('Runtime.enable');
    await send('Page.enable');

    // Log in through the real Playground screen endpoint.
    await send('Page.navigate', { url: `${url}/login` });
    await waitFor(`document.readyState === 'complete'`, 'login screen');
    const login = await evaluate(`fetch('/api/auth/login', {
        method: 'POST', headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ password: ${JSON.stringify(password)} })
    }).then((r) => r.json())`);
    assert.equal(login.success, true, 'Playground login failed');

    await send('Page.navigate', { url: `${url}/` });
    await waitFor(`Boolean(window.ALR_MENU_CATEGORIES)`, 'Playground menu categories');
    const catalog = await evaluate(`fetch('/api/v1/kit/catalog').then((r) => r.json())`);
    await waitFor(`(() => {
        const menu = window.ALR_MENU_CATEGORIES || {};
        let count = 0;
        for (const key of Object.keys(menu)) {
            for (const item of menu[key].items) if (item.kitApp) count += 1;
        }
        return count === ${catalog.apps.length};
    })()`, '100 kit items registered in Playground sections');

    // Every Kit JEV app is a regular item inside an existing section.
    const menuState = await evaluate(`(() => {
        const menu = window.ALR_MENU_CATEGORIES || {};
        const kit = [];
        const sections = {};
        for (const key of Object.keys(menu)) {
            const items = menu[key].items.filter((it) => it.kitApp);
            if (items.length) sections[key] = items.length;
            for (const it of items) {
                kit.push({ id: it.kitApp.id, modelo: it.kitApp.modelo, section: key, itemId: it.id });
            }
        }
        return {
            kit,
            sections,
            legacyDock: document.querySelectorAll('.dock-item-btn[data-category="kit_jev"]').length,
            legacyView: Boolean(document.getElementById('view-kit_jev')),
            legacyModal: Boolean(document.getElementById('kit-modal')),
            tabs: ['kjev-tab-app', 'kjev-tab-test'].map((id) => {
                const node = document.getElementById(id);
                return node ? node.textContent.trim() : null;
            }),
            modalHidden: document.getElementById('kjev-work-modal').hidden,
        };
    })()`);
    assert.equal(menuState.kit.length, 100, 'kit items registered');
    assert.equal(new Set(menuState.kit.map((item) => item.id)).size, 100, 'kit item ids unique');
    assert.equal(menuState.kit.filter((item) => item.modelo).length, 83, 'kit models');
    assert.equal(menuState.kit.filter((item) => !item.modelo).length, 17, 'kit interactive works');
    assert.deepEqual(menuState.sections, {
        decisions: 13,
        games: 6,
        database: 5,
        automation: 30,
        qa: 10,
        agent_ops: 31,
        tutorials: 5,
    });
    assert.equal(menuState.legacyDock, 0, 'legacy Kit JEV dock button must not exist');
    assert.equal(menuState.legacyView, false, 'legacy Kit JEV view must not exist');
    assert.equal(menuState.legacyModal, false, 'legacy kit-modal must not exist');
    assert.deepEqual(menuState.tabs, ['App', 'Test on ALR']);
    assert.equal(menuState.modalHidden, true);

    // Legacy /kit URL lands on the Playground home.
    const redirect = await evaluate(`fetch('/kit').then((r) => ({ url: r.url, status: r.status }))`);
    assert.equal(redirect.status, 200);
    assert.equal(new URL(redirect.url).pathname, '/', `/kit must land on /: ${redirect.url}`);

    // Section submenu renders kit items and the Playground search finds them.
    const submenuCheck = await evaluate(`(() => {
        window.selectCategory('decisions', false);
        const kitNodes = document.querySelectorAll('.submenu-item[data-kit-item="1"]').length;
        window.filterSubmenuItems('caixa-ferramenta');
        const found = Array.from(document.querySelectorAll('.submenu-item'))
            .find((node) => node.dataset.itemId === 'kit_caixa-ferramenta');
        window.filterSubmenuItems('');
        window.selectCategory('decisions', false);
        return { kitNodes, found: Boolean(found) };
    })()`);
    assert.ok(submenuCheck.kitNodes >= 1, 'decisions submenu must render kit items');
    assert.equal(submenuCheck.found, true, 'Playground submenu search must find a kit item');

    // Interactive app opens full screen and exposes the gateway check.
    await openKitItem('carro');
    await waitWorkStarted('carro embedded work');
    const carro = await evaluate(`(() => {
        const modal = document.getElementById('kjev-work-modal');
        const shell = modal.querySelector('.kjev-work-shell');
        const frame = document.getElementById('kjev-work-frame');
        return {
            modalWidth: modal.getBoundingClientRect().width,
            modalHeight: modal.getBoundingClientRect().height,
            shellWidth: shell.getBoundingClientRect().width,
            shellHeight: shell.getBoundingClientRect().height,
            frameWidth: frame.getBoundingClientRect().width,
            frameHeight: frame.getBoundingClientRect().height,
            viewportWidth: window.innerWidth,
            viewportHeight: window.innerHeight,
            src: frame.src,
            activeTab: document.getElementById('kjev-tab-app').classList.contains('active'),
            reloadHidden: document.getElementById('kjev-work-reload').hidden,
            stopHidden: document.getElementById('kjev-work-stop').hidden,
        };
    })()`);
    assert.ok(carro.src.includes('/__kit_work/carro/'), `carro frame url: ${carro.src}`);
    assert.ok(Math.abs(carro.modalWidth - carro.viewportWidth) <= 1
        && Math.abs(carro.modalHeight - carro.viewportHeight) <= 1,
        `full-screen modal size: ${carro.modalWidth}x${carro.modalHeight} vs ${carro.viewportWidth}x${carro.viewportHeight}`);
    assert.ok(Math.abs(carro.shellWidth - carro.viewportWidth) <= 1
        && Math.abs(carro.shellHeight - carro.viewportHeight) <= 1,
        `full-screen shell size: ${carro.shellWidth}x${carro.shellHeight}`);
    assert.ok(Math.abs(carro.frameWidth - carro.viewportWidth) <= 1,
        `iframe width must fill the viewport: ${carro.frameWidth} vs ${carro.viewportWidth}`);
    assert.ok(carro.frameHeight > carro.viewportHeight - 120,
        `iframe height too small: ${carro.frameHeight} vs ${carro.viewportHeight}`);
    assert.equal(carro.activeTab, true);
    assert.equal(carro.reloadHidden, false);
    assert.equal(carro.stopHidden, false);

    await evaluate(`document.getElementById('kjev-tab-test').click(); true`);
    await waitFor(
        `!document.getElementById('kjev-pane-test').hidden && Boolean(document.getElementById('kjev-test-probe'))`,
        'carro Test on ALR tab',
    );
    const carroTest = await evaluate(`({
        activeTab: document.getElementById('kjev-tab-test').classList.contains('active'),
        appPaneHidden: document.getElementById('kjev-pane-app').hidden,
        stopHidden: document.getElementById('kjev-work-stop').hidden,
        reloadHidden: document.getElementById('kjev-work-reload').hidden,
        bodyText: document.getElementById('kjev-pane-test').textContent,
    })`);
    assert.equal(carroTest.activeTab, true);
    assert.equal(carroTest.appPaneHidden, true);
    assert.equal(carroTest.stopHidden, true);
    assert.equal(carroTest.reloadHidden, true);
    assert.ok(carroTest.bodyText.includes('POST /v1/decide'), 'interactive test tab must explain the gateway');
    const carroWorkStatus = await runWorkApiTest();
    assert.ok(carroWorkStatus.startsWith('App + ALR OK'), `carro work API test: ${carroWorkStatus}`);
    assert.ok(carroWorkStatus.includes('ALR called') && carroWorkStatus.includes('$0.00'),
        `carro work API test evidence: ${carroWorkStatus}`);
    const carroWorkResult = await evaluate(`({
        pills: Array.from(document.querySelectorAll('#kjev-test-work-result .kjev-res-pill')).map((n) => n.textContent),
        steps: document.querySelectorAll('#kjev-test-work-result .kjev-work-step').length,
        okSteps: document.querySelectorAll('#kjev-test-work-result .kjev-work-step:not(.erro)').length, // i18n-exempt: CSS class selector
        highlights: Array.from(document.querySelectorAll('#kjev-test-work-result .kjev-work-hl-label')).map((n) => n.textContent),
        values: Array.from(document.querySelectorAll('#kjev-test-work-result .kjev-work-hl-value')).map((n) => n.textContent),
        raw: document.querySelector('#kjev-test-work-result details.kjev-raw-response pre')?.textContent || '',
        notice: document.querySelector('#kjev-test-work-result .kjev-notice')?.textContent || '',
    })`);
    assert.ok(carroWorkResult.pills.includes('App + ALR OK'), `carro work pills: ${carroWorkResult.pills}`);
    assert.ok(carroWorkResult.pills.includes('ALR called'), `carro work ALR pill: ${carroWorkResult.pills}`);
    assert.ok(carroWorkResult.highlights.includes('Action'), `carro work highlights: ${carroWorkResult.highlights}`);
    assert.ok(carroWorkResult.values.length >= 4, 'carro work highlights missing');
    assert.ok(carroWorkResult.steps >= 1 && carroWorkResult.okSteps === carroWorkResult.steps,
        `carro work step cards: ${carroWorkResult.steps}/${carroWorkResult.okSteps}`);
    assert.ok(carroWorkResult.raw.includes('"request"') && carroWorkResult.raw.includes('"response"')
        && carroWorkResult.raw.includes('"_jev"'), 'carro work raw JSON missing');
    assert.equal(carroWorkResult.notice, '');
    const probeStatus = await runProbe();
    assert.ok(probeStatus.includes('ALR local'), `gateway probe provider: ${probeStatus}`);
    const probeResult = await evaluate(`({
        cards: document.querySelectorAll('#kjev-test-result .kjev-res-card').length,
        tags: document.querySelectorAll('#kjev-test-result .kjev-tag').length,
        pills: document.querySelectorAll('#kjev-test-result .kjev-res-pill').length,
        values: Array.from(document.querySelectorAll('#kjev-test-result .kjev-ans-value')).map((n) => n.textContent),
    })`);
    assert.equal(probeResult.cards, 3, 'gateway probe must render noul, choice and score answers');
    assert.ok(probeResult.pills >= 4, 'gateway probe summary pills missing');
    assert.ok(probeResult.values.some((text) => text.includes('score =')), 'score answer missing');

    // Back to App tab keeps the running work; stop and reload are testable.
    await evaluate(`document.getElementById('kjev-tab-app').click(); true`);
    await waitFor(
        `!document.getElementById('kjev-pane-app').hidden && document.getElementById('kjev-tab-app').classList.contains('active')`,
        'carro App tab back',
    );
    const carroBack = await evaluate(`({
        src: document.getElementById('kjev-work-frame').src,
        status: document.getElementById('kjev-work-status').textContent,
    })`);
    assert.ok(carroBack.src.includes('/__kit_work/carro/'), `carro frame after tab switch: ${carroBack.src}`);
    assert.ok(carroBack.status.startsWith('Running inside'), `carro status after tab switch: ${carroBack.status}`);
    await evaluate(`document.getElementById('kjev-work-stop').click(); true`);
    await waitFor(
        `document.getElementById('kjev-work-status').textContent.startsWith('Stopped.')`,
        'carro stop status',
    );
    await waitWorkStopped('carro');
    await evaluate(`document.getElementById('kjev-work-reload').click(); true`);
    await waitWorkStarted('carro reloaded');
    await evaluate(`document.getElementById('kjev-work-close').click(); true`);
    await closeModal();
    await waitWorkStopped('carro');

    // Model with examples: embedded Node app in App tab, ALR tests in Test tab.
    await openKitItem('caixa-ferramenta');
    await waitFor(
        `(() => {
            const frame = document.getElementById('kjev-work-frame');
            return Boolean(frame) && frame.src.includes('/__kit_work/caixa-ferramenta/caixa-ferramenta/')
                && frame.contentDocument && frame.contentDocument.readyState === 'complete'
                && frame.contentDocument.body && frame.contentDocument.body.innerText.trim().length > 10;
        })()`,
        'caixa embedded Node app',
        30000,
    );
    await evaluate(`document.getElementById('kjev-tab-test').click(); true`);
    await waitFor(
        `Boolean(document.getElementById('kjev-test-run')) && document.querySelectorAll('.kjev-case-chip').length === 6`,
        'caixa test panel',
    );
    const caseInfo = await evaluate(`({
        chips: Array.from(document.querySelectorAll('.kjev-case-chip')).map((node) => node.textContent),
        questions: document.querySelectorAll('.kjev-q-card').length,
        state: document.getElementById('kjev-test-state').value,
        editable: !document.getElementById('kjev-test-state').readOnly,
        tags: document.querySelectorAll('.kjev-q-card .kjev-tag').length,
    })`);
    assert.equal(caseInfo.chips.length, 6);
    assert.ok(caseInfo.chips[0].startsWith('Example 1'));
    assert.ok(caseInfo.questions >= 1);
    assert.ok(caseInfo.state.trim().length > 0 && caseInfo.editable);
    assert.ok(caseInfo.tags >= 1, 'question tags missing');

    await evaluate(`document.querySelectorAll('.kjev-case-chip')[1].click(); true`);
    await waitFor(`document.querySelectorAll('.kjev-case-chip')[1].classList.contains('active')`, 'case 2 active');
    const stateCase2 = await evaluate(`document.getElementById('kjev-test-state').value`);
    assert.notEqual(stateCase2, caseInfo.state, 'case switch must load a different state');
    await evaluate(`document.querySelectorAll('.kjev-case-chip')[0].click(); true`);
    await waitFor(`document.querySelectorAll('.kjev-case-chip')[0].classList.contains('active')`, 'case 1 active');
    assert.equal(await evaluate(`document.getElementById('kjev-test-state').value`), caseInfo.state);

    await evaluate(`(() => {
        const area = document.getElementById('kjev-test-state');
        const state = JSON.parse(area.value);
        state.edited_in_playground = true;
        area.value = JSON.stringify(state);
        return true;
    })()`);
    const caixaStatus = await runCase();
    assert.ok(caixaStatus.includes('1/1 labeled questions correct'), `caixa run: ${caixaStatus}`);
    const caixaResult = await evaluate(`({
        cards: document.querySelectorAll('#kjev-test-result .kjev-res-card').length,
        correct: document.querySelectorAll('#kjev-test-result .kjev-res-badge.correct').length,
        unl: document.querySelectorAll('#kjev-test-result .kjev-res-badge.unlabeled').length,
        probabilities: document.querySelectorAll('#kjev-test-result .kjev-prob-row').length,
        expected: document.querySelectorAll('#kjev-test-result .kjev-ans-value.expected').length,
        raw: document.querySelector('#kjev-test-result details.kjev-raw-response pre')?.textContent || '',
    })`);
    assert.equal(caixaResult.correct, 1);
    assert.ok(caixaResult.probabilities >= 2, 'choice probability bars missing');
    assert.equal(caixaResult.expected, 1);
    assert.ok(caixaResult.raw.includes('"answers"'));
    await evaluate(`document.getElementById('kjev-work-close').click(); true`);
    await closeModal();
    await waitWorkStopped('caixa-ferramenta');

    // Model with choice, noul and score questions in one batch.
    await openKitById('alarme-crise-marca', 'test');
    await waitFor(`Boolean(document.getElementById('kjev-test-run')) && document.querySelectorAll('.kjev-q-card').length === 18`, 'alarme detail');
    const mixed = await evaluate(`({
        questions: document.querySelectorAll('.kjev-q-card').length,
        choice: document.querySelectorAll('.kjev-q-card .kjev-tag.choice').length,
        noul: document.querySelectorAll('.kjev-q-card .kjev-tag.noul').length,
        score: document.querySelectorAll('.kjev-q-card .kjev-tag.score').length,
        criteria: document.querySelectorAll('.kjev-q-criteria').length,
        labels: {
            run: document.getElementById('kjev-test-run').textContent,
            state: Array.from(document.querySelectorAll('.kjev-test-col h3')).map((node) => node.textContent),
        },
    })`);
    assert.equal(mixed.questions, 18);
    assert.ok(mixed.choice > 0 && mixed.noul > 0 && mixed.score > 0, 'expected all three primitives');
    assert.ok(mixed.labels.state.includes('State (editable)'));
    assert.equal(mixed.labels.run, '▶ Run on ALR');
    const mixedStatus = await runCase();
    assert.ok(mixedStatus.includes('15/15 labeled questions correct'), `mixed run: ${mixedStatus}`);
    const mixedResult = await evaluate(`({
        cards: document.querySelectorAll('#kjev-test-result .kjev-res-card').length,
        correct: document.querySelectorAll('#kjev-test-result .kjev-res-badge.correct').length,
        unl: document.querySelectorAll('#kjev-test-result .kjev-res-badge.unlabeled').length,
        noulValues: document.querySelectorAll('#kjev-test-result .kjev-ans-value.pos, #kjev-test-result .kjev-ans-value.neg').length,
        probabilities: document.querySelectorAll('#kjev-test-result .kjev-prob-row').length,
        expected: document.querySelectorAll('#kjev-test-result .kjev-ans-value.expected').length,
        legendLines: document.querySelectorAll('#kjev-test-result .kjev-ans-line').length,
        raw: document.querySelector('#kjev-test-result details.kjev-raw-response pre')?.textContent || '',
    })`);
    assert.equal(mixedResult.cards, 18);
    assert.equal(mixedResult.correct, 15);
    assert.equal(mixedResult.unl, 3);
    assert.ok(mixedResult.noulValues > 0, 'noul values missing');
    assert.ok(mixedResult.probabilities > 0, 'choice/score probability bars missing');
    assert.equal(mixedResult.expected, 15);
    assert.ok(mixedResult.legendLines > 0, 'score legend lines missing');
    assert.ok(mixedResult.raw.includes('"answers"'));
    await evaluate(`document.getElementById('kjev-work-close').click(); true`);
    await closeModal();

    // Schema-only model (smoke example without answer key).
    await openKitById('vitrine-rosto', 'test');
    await waitFor(`Boolean(document.getElementById('kjev-test-run')) && document.querySelectorAll('.kjev-case-chip').length === 1`, 'vitrine detail');
    const smokeInfo = await evaluate(`({
        chips: Array.from(document.querySelectorAll('.kjev-case-chip')).map((node) => node.textContent),
        questions: document.querySelectorAll('.kjev-q-card').length,
    })`);
    assert.ok(smokeInfo.chips[0].includes('Schema example'));
    const smokeStatus = await runCase();
    assert.ok(smokeStatus.startsWith('Done in') && smokeStatus.includes('example without answer key'),
        `smoke run: ${smokeStatus}`);
    const smokeResult = await evaluate(`({
        cards: document.querySelectorAll('#kjev-test-result .kjev-res-card').length,
        unl: document.querySelectorAll('#kjev-test-result .kjev-res-badge.unlabeled').length,
        expected: document.querySelectorAll('#kjev-test-result .kjev-ans-value.expected').length,
    })`);
    assert.equal(smokeResult.cards, smokeInfo.questions);
    assert.equal(smokeResult.unl, smokeResult.cards);
    assert.equal(smokeResult.expected, 0);
    await evaluate(`document.getElementById('kjev-work-close').click(); true`);
    await closeModal();

    // Deep link to a specific tab of a kit item.
    await send('Page.navigate', { url: `${url}/?kit=caixa-ferramenta&tab=test` });
    await waitFor(
        `Boolean(document.getElementById('kjev-work-modal')
            && !document.getElementById('kjev-work-modal').hidden
            && document.getElementById('kjev-tab-test')
            && document.getElementById('kjev-tab-test').classList.contains('active')
            && document.getElementById('kjev-test-run')
            && document.querySelectorAll('.kjev-case-chip').length === 6)`,
        'deep link to Test on ALR tab',
        30000,
    );
    const deep = await evaluate(`({
        search: window.location.search,
        meta: document.getElementById('kjev-work-meta').textContent,
        chips: document.querySelectorAll('.kjev-case-chip').length,
        activeItem: (document.querySelector('.submenu-item.active[data-kit-item="1"]') || { dataset: {} }).dataset.itemId || null,
    })`);
    assert.ok(deep.meta.includes('caixa-ferramenta'));
    assert.ok(deep.search.includes('kit=caixa-ferramenta') && deep.search.includes('tab=test'));
    assert.equal(deep.chips, 6);
    assert.equal(deep.activeItem, 'kit_caixa-ferramenta');
    await evaluate(`document.getElementById('kjev-work-close').click(); true`);
    await closeModal();
    const afterClose = await evaluate(`window.location.search`);
    assert.ok(!afterClose.includes('kit=') && !afterClose.includes('tab='), `URL after close: ${afterClose}`);

    // Optional full sweep: test all 100 apps (17 works + 83 models, all batches).
    const sweep = { models: 0, batches: 0, questions: 0, labeled: 0, works: 0 };
    if (fullSweep) {
        const fullCatalog = await evaluate(`fetch('/api/v1/kit/catalog').then((r) => r.json())`);
        for (const summary of fullCatalog.apps) {
            try {
                if (!summary.modelo) {
                    await openKitItem(summary.id);
                    await waitWorkStarted(`managed work ${summary.id}`);
                    const frameUrl = await evaluate(`document.getElementById('kjev-work-frame').src`);
                    assert.ok(frameUrl.includes(`/__kit_work/${summary.id}/`), `managed work ${summary.id} frame: ${frameUrl}`);
                    await evaluate(`document.getElementById('kjev-tab-test').click(); true`);
                    await waitFor(`Boolean(document.getElementById('kjev-test-probe'))`, `probe for ${summary.id}`);
                    const status = await runProbe();
                    assert.ok(status.startsWith('Gateway ok'), `managed work ${summary.id} probe: ${status}`);
                    await evaluate(`document.getElementById('kjev-work-close').click(); true`);
                    await closeModal();
                    await waitWorkStopped(summary.id);
                    sweep.works += 1;
                    continue;
                }
                await openKitById(summary.id, 'test');
                await waitFor(`Boolean(document.getElementById('kjev-test-run'))`, `test panel ${summary.id}`, 30000);
                const detail = await evaluate(
                    `fetch('/api/v1/kit/app/${encodeURIComponent(summary.id)}').then((r) => r.json())`,
                );
                const batches = detail.casos.length
                    ? detail.casos.map((item) => ({ request: item.request, esperado: item.esperado || {} }))
                    : [{ request: detail.smoke, esperado: {} }];
                const chips = await evaluate(`document.querySelectorAll('.kjev-case-chip').length`);
                assert.equal(chips, batches.length, `case chip count mismatch for ${summary.id}`);
                for (let idx = 0; idx < batches.length; idx++) {
                    if (idx > 0) {
                        await evaluate(`document.querySelectorAll('.kjev-case-chip')[${idx}].click(); true`);
                        await waitFor(
                            `document.querySelectorAll('.kjev-case-chip')[${idx}].classList.contains('active')`,
                            `case ${idx + 1} active for ${summary.id}`,
                        );
                    }
                    const qCount = Object.keys(batches[idx].request.questions || {}).length;
                    const labeled = Object.keys(batches[idx].esperado || {}).length;
                    const status = await runCase();
                    assert.ok(status.startsWith('Done in'), `run failed for ${summary.id}: ${status}`);
                    const dom = await evaluate(`({
                        questions: document.querySelectorAll('.kjev-q-card').length,
                        cards: document.querySelectorAll('#kjev-test-result .kjev-res-card').length,
                        correct: document.querySelectorAll('#kjev-test-result .kjev-res-badge.correct').length,
                        incorrect: document.querySelectorAll('#kjev-test-result .kjev-res-badge.incorrect').length,
                        abstained: document.querySelectorAll('#kjev-test-result .kjev-res-badge.abstained').length,
                        unl: document.querySelectorAll('#kjev-test-result .kjev-res-badge.unlabeled').length,
                        expected: document.querySelectorAll('#kjev-test-result .kjev-ans-value.expected').length,
                        raw: document.querySelector('#kjev-test-result details.kjev-raw-response pre')?.textContent || '',
                    })`);
                    assert.equal(dom.questions, qCount, 'question cards mismatch');
                    assert.equal(dom.cards, qCount, 'result cards mismatch');
                    assert.equal(dom.correct, labeled, 'correct badge mismatch');
                    assert.equal(dom.incorrect, 0, 'incorrect badge present');
                    assert.equal(dom.abstained, 0, 'abstained badge present');
                    assert.equal(dom.unl, qCount - labeled, 'unlabeled badge mismatch');
                    assert.equal(dom.expected, labeled, 'answer-key value mismatch');
                    assert.ok(dom.raw.includes('"answers"'), 'raw response missing');
                    sweep.batches += 1;
                    sweep.questions += qCount;
                    sweep.labeled += labeled;
                }
                sweep.models += 1;
                await evaluate(`document.getElementById('kjev-work-close').click(); true`);
                await closeModal();
            } catch (err) {
                throw new Error(`full UI sweep failed at ${summary.id}: ${err.message}`);
            }
        }
        assert.equal(sweep.works, 17, `interactive works: ${sweep.works}`);
        assert.equal(sweep.models, 83, `models: ${sweep.models}`);
        assert.equal(sweep.batches, 222, `batches: ${sweep.batches}`);
        assert.equal(sweep.questions, 2053, `questions: ${sweep.questions}`);
        assert.equal(sweep.labeled, 1431, `labels: ${sweep.labeled}`);
    }

    // Aggregate "Test all" from the Test on ALR tab.
    await openKitById('caixa-ferramenta', 'test');
    await waitFor(`Boolean(document.getElementById('kjev-test-run'))`, 'caixa test panel for aggregate');
    await evaluate(`document.getElementById('kjev-test-all-run').click(); true`);
    await waitFor(
        `(() => { const b = document.getElementById('kjev-test-all-run'); const s = document.getElementById('kjev-test-all-status'); return Boolean(b) && !b.disabled && Boolean(s) && s.textContent.includes('83/83 models run'); })()`,
        'test-all completion',
        180000,
    );
    await waitFor(
        `!document.getElementById('kjev-test-all-results').hidden
            && document.querySelectorAll('#kjev-test-all-results .kjev-test-all-row').length === 83`,
        'test-all result rows',
        10000,
    );
    const aggregate = await evaluate(`({
        status: document.getElementById('kjev-test-all-status').textContent,
        errorClass: document.getElementById('kjev-test-all-status').classList.contains('erro'), // i18n-exempt: CSS class selector
        rows: document.querySelectorAll('#kjev-test-all-results .kjev-test-all-row').length,
        okCells: document.querySelectorAll('#kjev-test-all-results .kjev-test-all-cell.ok').length,
        primitives: document.querySelector('#kjev-test-all-results .kjev-test-all-primitives')?.textContent || '',
    })`);
    assert.equal(aggregate.errorClass, false);
    assert.ok(aggregate.status.includes('83/83 models run') && !aggregate.status.includes('failures'),
        `test-all status: ${aggregate.status}`);
    assert.ok(aggregate.status.includes('1431/1431 decided') && aggregate.status.includes('0 abstentions'));
    assert.equal(aggregate.rows, 83);
    assert.equal(aggregate.okCells, 83);
    assert.ok(aggregate.primitives.includes('CHOICE:') && aggregate.primitives.includes('NOUL:')
        && aggregate.primitives.includes('SCORE:'));

    // Aggregate "Test all works" runs all 17 interactive works through ALR.
    await waitFor(`Boolean(document.getElementById('kjev-test-all-works-run'))`, 'test all works button');
    await evaluate(`document.getElementById('kjev-test-all-works-run').click(); true`);
    await waitFor(
        `(() => { const b = document.getElementById('kjev-test-all-works-run'); const s = document.getElementById('kjev-test-all-works-status'); return Boolean(b) && !b.disabled && Boolean(s) && (s.textContent.includes('works OK with ALR') || s.textContent.startsWith('Works test failed')); })()`,
        'test-all-works completion',
        180000,
    );
    await waitFor(
        `!document.getElementById('kjev-test-all-works-results').hidden
            && document.querySelectorAll('#kjev-test-all-works-results .kjev-test-all-row').length === 17`,
        'works result rows',
        10000,
    );
    const worksAggregate = await evaluate(`(() => {
        const rows = Array.from(document.querySelectorAll('#kjev-test-all-works-results .kjev-test-all-row'));
        const cells = rows.map((row) => Array.from(row.querySelectorAll('.kjev-test-all-cell')).map((n) => n.textContent));
        const status = document.getElementById('kjev-test-all-works-status');
        return {
            text: status.textContent,
            errorClass: status.classList.contains('erro'), // i18n-exempt: CSS class selector
            rows: rows.length,
            statuses: cells.map((row) => row[0]),
            alrCells: cells.map((row) => row[1]),
            stepCells: cells.map((row) => row[2]),
            pills: Array.from(document.querySelectorAll('#kjev-test-all-works-results .kjev-res-pill')).map((n) => n.textContent),
        };
    })()`);
    assert.equal(worksAggregate.errorClass, false);
    assert.ok(worksAggregate.text.includes('17/17 works OK with ALR')
        && worksAggregate.text.includes('17 ALR calls confirmed')
        && !worksAggregate.text.includes('not testable')
        && !worksAggregate.text.includes('failed'), `test-all-works status: ${worksAggregate.text}`);
    assert.equal(worksAggregate.rows, 17);
    assert.equal(worksAggregate.statuses.filter((text) => text === 'ok').length, 17);
    assert.equal(worksAggregate.statuses.filter((text) => text === 'n/a').length, 0);
    assert.equal(worksAggregate.statuses.filter((text) => text === 'error').length, 0);
    assert.equal(worksAggregate.alrCells.filter((text) => text === 'ALR ✓').length, 17);
    assert.equal(worksAggregate.alrCells.filter((text) => text === 'no ALR').length, 0);
    assert.ok(worksAggregate.stepCells.some((text) => /^\d+ API steps$/.test(text)), 'API step count missing');
    assert.ok(worksAggregate.pills.some((text) => text.includes('works OK with ALR')));
    assert.ok(worksAggregate.pills.some((text) => text.includes('17 ALR calls confirmed')));
    assert.ok(worksAggregate.pills.includes('$0.00'));

    // Clicking a result row opens that app in the Test on ALR tab.
    await evaluate(`document.querySelector('#kjev-test-all-results .kjev-test-all-row[data-id="alarme-crise-marca"]').click(); true`);
    await waitFor(
        `document.getElementById('kjev-work-meta').textContent.includes('alarme-crise-marca')
            && document.getElementById('kjev-tab-test').classList.contains('active')
            && Boolean(document.getElementById('kjev-test-run'))`,
        'test-all row navigation',
        30000,
    );
    const navigated = await evaluate(`({
        meta: document.getElementById('kjev-work-meta').textContent,
        rowActive: document.querySelector('#kjev-test-all-results .kjev-test-all-row[data-id="alarme-crise-marca"]').classList.contains('active'),
        chips: document.querySelectorAll('.kjev-case-chip').length,
    })`);
    assert.ok(navigated.meta.includes('alarme-crise-marca'));
    assert.equal(navigated.rowActive, true);
    assert.ok(navigated.chips > 0);
    await capture();
    await evaluate(`document.getElementById('kjev-work-close').click(); true`);
    await closeModal();

    // Narrow mobile viewport: test pane stacks without horizontal overflow.
    await send('Emulation.setDeviceMetricsOverride', {
        width: 390, height: 844, deviceScaleFactor: 1, mobile: true,
    });
    await send('Page.navigate', { url: `${url}/?kit=caixa-ferramenta&tab=test` });
    await waitFor(
        `Boolean(document.getElementById('kjev-work-modal')
            && !document.getElementById('kjev-work-modal').hidden
            && document.getElementById('kjev-test-run')
            && document.querySelectorAll('.kjev-case-chip').length === 6)`,
        'mobile test tab',
        30000,
    );
    const mobile = await evaluate(`(() => {
        const modal = document.getElementById('kjev-work-modal');
        const pane = document.getElementById('kjev-pane-test');
        const stateArea = document.getElementById('kjev-test-state');
        const grid = document.querySelector('.kjev-test-grid');
        return {
            width: window.innerWidth,
            scrollWidth: document.documentElement.scrollWidth,
            modalWidth: modal.getBoundingClientRect().width,
            paneScrollWidth: pane.scrollWidth,
            paneClientWidth: pane.clientWidth,
            stateWidth: stateArea.getBoundingClientRect().width,
            columns: getComputedStyle(grid).gridTemplateColumns.trim().split(/\s+/).length,
        };
    })()`);
    assert.ok(mobile.width <= 400, `unexpected mobile viewport: ${mobile.width}`);
    assert.ok(mobile.scrollWidth <= mobile.width + 1,
        `mobile horizontal overflow: ${mobile.scrollWidth} > ${mobile.width}`);
    assert.ok(mobile.modalWidth <= 390, `mobile modal overflow: ${mobile.modalWidth}`);
    assert.ok(mobile.paneScrollWidth <= mobile.paneClientWidth + 1,
        `mobile test pane overflow: ${mobile.paneScrollWidth} > ${mobile.paneClientWidth}`);
    assert.ok(mobile.stateWidth > 150, 'mobile state editor too narrow');
    assert.equal(mobile.columns, 1, `mobile test grid columns: ${mobile.columns}`);
    const mobileStatus = await runCase();
    assert.ok(mobileStatus.includes('1/1 labeled questions correct'), `mobile run: ${mobileStatus}`);
    await evaluate(`document.getElementById('kjev-work-close').click(); true`);
    await closeModal();
    await send('Emulation.clearDeviceMetricsOverride');

    assert.deepEqual(browserErrors, [], `browser errors: ${browserErrors.join(' | ')}`);
    console.log(JSON.stringify({
        kitItems: menuState.kit.length,
        sections: menuState.sections,
        modal: 'full viewport',
        tabs: ['App', 'Test on ALR'],
        work: { carro: 'embedded, app API test, gateway probe, stop, reload' },
        examples: { caixa: 6, alarme: 18, smokeOnly: smokeInfo.questions },
        deepLink: 'ok',
        fullSweep: fullSweep ? sweep : 'skipped (use --full)',
        mobile: '390x844 ok',
        aggregate: {
            executed: '83/83',
            decided: '1431/1431',
            rows: aggregate.rows,
            okCells: aggregate.okCells,
        },
        worksAggregate: {
            executed: '17/17',
            alrConfirmed: 17,
            unavailable: 0,
            rows: worksAggregate.rows,
        },
        browserErrors: 0,
    }, null, 2));
    console.log('KIT JEV PLAYGROUND BROWSER CHECK PASSED');
} finally {
    if (socket) socket.close();
    browser.kill();
}
