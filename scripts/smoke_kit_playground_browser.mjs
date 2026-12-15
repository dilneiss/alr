// Real-browser verification of the /kit page inside the ALR Playground.
// Uses Node 24's built-in WebSocket and a local Chrome/Edge browser.
// Usage: node scripts/smoke_kit_playground_browser.mjs URL PASSWORD [SCREENSHOT.png]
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
assert.ok(url, 'usage: node scripts/smoke_kit_playground_browser.mjs URL PASSWORD [SCREENSHOT.png]');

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
            if (Date.now() > deadline) throw new Error(`Timeout waiting for ${label}`);
            await delay(25);
        }
    };
    const modalHidden = () => evaluate(`document.getElementById('kit-modal').hidden`);
    const closeModal = async () => {
        await waitFor(`document.getElementById('kit-modal').hidden`, 'modal to close');
    };
    const visibleIds = () => evaluate(
        `Array.from(document.querySelectorAll('#secoes .app')).filter((n) => n.style.display !== 'none').map((n) => n.dataset.id)`,
    );
    const setFilter = async (id, checked) => evaluate(`(() => {
        const node = document.getElementById(${JSON.stringify(id)});
        node.checked = ${checked};
        node.dispatchEvent(new Event('input', { bubbles: true }));
        return true;
    })()`);
    const setSearch = async (value) => evaluate(`(() => {
        const node = document.getElementById('busca');
        node.value = ${JSON.stringify(value)};
        node.dispatchEvent(new Event('input', { bubbles: true }));
        return true;
    })()`);
    const openCard = async (appId) => {
        await evaluate(`document.querySelector('#secoes .app[data-id=${JSON.stringify(appId)}]').click(); true`);
        await waitFor(
            `!document.getElementById('kit-modal').hidden && document.getElementById('det-titulo').textContent !== 'Loading…' && document.getElementById('det-meta').textContent.includes(${JSON.stringify(appId)})`,
            `modal for ${appId}`,
        );
    };
    const runDetail = async () => {
        await evaluate(`document.getElementById('det-run').click(); true`);
        await waitFor(
            `(() => { const s = document.getElementById('det-run-status').textContent; return s.startsWith('Done in') || s.startsWith('Run failed'); })()`,
            'kit run result',
            30000,
        );
        return evaluate(`document.getElementById('det-run-status').textContent`);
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

    await send('Page.navigate', { url: `${url}/kit` });
    await waitFor(`document.querySelectorAll('#secoes .app').length === 100`, '100 kit cards');
    await waitFor(`document.getElementById('f-contagem').textContent === '100 of 100 apps'`, 'catalog count');

    // Catalog structure and English labels.
    const initial = await evaluate(`({
        h1: document.querySelector('h1').textContent,
        button: document.getElementById('btn-testar').textContent,
        kpis: ['kpi-total', 'kpi-modelos', 'kpi-exemplos', 'kpi-gabarito'].map((id) => document.getElementById(id).textContent),
        sections: Array.from(document.querySelectorAll('#secoes section')).map((s) => ({
            title: s.querySelector('h2').textContent,
            cards: s.querySelectorAll('.app').length
        })),
        labels: Array.from(document.querySelectorAll('.filtros label')).map((n) => n.textContent.trim())
    })`);
    assert.ok(initial.h1.includes('Kit JEV 100'));
    assert.equal(initial.button, 'Test the 83 models with ALR');
    assert.deepEqual(initial.kpis, ['100', '83', '49', '42']);
    assert.deepEqual(initial.sections, [
        { title: 'Runnable JEV models', cards: 83 },
        { title: 'Interactive apps (works)', cards: 17 },
    ]);
    assert.ok(initial.labels.includes('Only runnable models') && initial.labels.includes('Only with answer key'));

    // Search and filters.
    await setSearch('caixa-ferramenta');
    assert.deepEqual(await visibleIds(), ['caixa-ferramenta']);
    assert.equal(await evaluate(`document.getElementById('f-contagem').textContent`), '1 of 100 apps');
    assert.equal(await evaluate(`document.querySelectorAll('#secoes section')[1].style.display`), 'none');
    await setSearch('');
    assert.equal((await visibleIds()).length, 100);

    await setFilter('f-modelos', true);
    assert.equal((await visibleIds()).length, 83);
    assert.equal(await evaluate(`document.querySelectorAll('#secoes section')[1].style.display`), 'none');
    await setFilter('f-modelos', false);
    await setFilter('f-exemplos', true);
    assert.equal((await visibleIds()).length, 49);
    await setFilter('f-exemplos', false);
    await setFilter('f-gabarito', true);
    assert.equal((await visibleIds()).length, 42);
    assert.equal(await evaluate(`document.getElementById('f-contagem').textContent`), '42 of 100 apps');
    await setFilter('f-gabarito', false);
    assert.equal((await visibleIds()).length, 100);

    // Interactive work opens metadata only, with no ALR run button.
    await openCard('cluely');
    const workDetail = await evaluate(`({
        title: document.getElementById('det-titulo').textContent,
        notice: document.querySelector('.detalhe-aviso')?.textContent || '',
        run: Boolean(document.getElementById('det-run')),
        chips: document.querySelectorAll('.caso-chip').length
    })`);
    assert.ok(workDetail.title.includes('Mini Cluely'));
    assert.ok(workDetail.notice.includes('17 interactive apps') && workDetail.notice.includes('examples/kit-jev/apps/cluely'));
    assert.ok(workDetail.notice.includes('JEV_GATEWAY_URL') && workDetail.notice.includes('POST /v1/decide'));
    assert.equal(workDetail.run, false);
    assert.equal(workDetail.chips, 0);
    await evaluate(`document.getElementById('det-gateway-btn').click(); true`);
    await waitFor(`document.getElementById('det-gateway-out').textContent.includes('"provider": "ALR local"')`, 'cluely gateway result');
    const gatewayResult = await evaluate(`document.getElementById('det-gateway-out').textContent`);
    assert.ok(gatewayResult.includes('"answers"') && gatewayResult.includes('"cost": 0'),
        'interactive gateway test must show answers and zero cost');
    assert.ok(gatewayResult.includes('"type": "noul"') && gatewayResult.includes('"type": "choice"'),
        'interactive gateway test must show noul and choice answers');
    await evaluate(`document.getElementById('det-work-open').click(); true`);
    await waitFor(
        `(() => { const s = document.getElementById('work-status').textContent; return s.startsWith('Running at') || s.startsWith('Could not start'); })()`,
        'cluely managed work',
        30000,
    );
    const workStatus = await evaluate(`document.getElementById('work-status').textContent`);
    assert.ok(workStatus.startsWith('Running at'), `cluely work did not start: ${workStatus}`);
    const workUrl = await evaluate(`document.getElementById('work-frame').src`);
    assert.ok(workUrl.startsWith('http://127.0.0.1:'), `cluely work frame URL: ${workUrl}`);
    await evaluate(`document.getElementById('work-close').click(); true`);
    await waitFor(`document.getElementById('work-overlay').hidden`, 'cluely work overlay close');
    await waitFor(`fetch('/api/v1/kit/work/cluely/status').then((r) => r.json()).then((d) => d.running === false)`, 'cluely work stop');
    await evaluate(`document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' })); true`);
    await closeModal();

    // Model with examples: case switch, editable state, edited run, original run.
    await openCard('caixa-ferramenta');
    await waitFor(`Boolean(document.getElementById('det-run'))`, 'caixa detail');
    const caseInfo = await evaluate(`({
        chips: Array.from(document.querySelectorAll('.caso-chip')).map((n) => n.textContent),
        questions: document.querySelectorAll('.q-card').length,
        state: document.getElementById('det-state').value,
        editable: !document.getElementById('det-state').readOnly
    })`);
    assert.equal(caseInfo.chips.length, 6);
    assert.ok(caseInfo.chips[0].startsWith('Example 1'));
    assert.ok(caseInfo.questions >= 1);
    assert.ok(caseInfo.state.trim().length > 0 && caseInfo.editable);

    await evaluate(`document.querySelectorAll('.caso-chip')[1].click(); true`);
    await waitFor(`document.querySelectorAll('.caso-chip')[1].classList.contains('ativo')`, 'case 2 active');
    const stateCase2 = await evaluate(`document.getElementById('det-state').value`);
    assert.notEqual(stateCase2, caseInfo.state, 'case switch must load a different state');
    await evaluate(`document.querySelectorAll('.caso-chip')[0].click(); true`);
    await waitFor(`document.querySelectorAll('.caso-chip')[0].classList.contains('ativo')`, 'case 1 active');
    assert.equal(await evaluate(`document.getElementById('det-state').value`), caseInfo.state);

    await evaluate(`(() => {
        const area = document.getElementById('det-state');
        area.value = '{"contexto":{"empresa":"Edited in Playground"},"tarefa":"edited state"}';
        area.dispatchEvent(new Event('input', { bubbles: true }));
        return true;
    })()`);
    const editedStatus = await runDetail();
    assert.ok(editedStatus.startsWith('Done in'), `edited-state run failed: ${editedStatus}`);
    let result = await evaluate(`({
        cards: document.querySelectorAll('#det-resultado .res-card').length,
        keys: document.querySelectorAll('#det-resultado .ans-value.expected-val').length,
        raw: document.querySelector('#det-resultado details.raw-response pre')?.textContent || '',
        questionCards: document.querySelectorAll('.q-card').length
    })`);
    assert.equal(result.cards, result.questionCards);
    assert.equal(result.keys, result.cards);
    assert.ok(result.raw.includes('"answers"'), 'raw ALR response JSON missing');

    await evaluate(`(() => {
        const area = document.getElementById('det-state');
        area.value = ${JSON.stringify(caseInfo.state)};
        area.dispatchEvent(new Event('input', { bubbles: true }));
        return true;
    })()`);
    const originalStatus = await runDetail();
    assert.ok(originalStatus.includes('1/1 labeled questions correct'), `original run: ${originalStatus}`);
    result = await evaluate(`({
        correct: document.querySelectorAll('#det-resultado .res-badge.correct').length,
        probabilities: document.querySelectorAll('#det-resultado .prob-row').length
    })`);
    assert.equal(result.correct, 1);
    assert.ok(result.probabilities >= 2, 'choice probability bars missing');
    await evaluate(`document.getElementById('fechar-modal').click(); true`);
    await closeModal();

    // Model with choice, noul and score questions in one batch.
    await openCard('alarme-crise-marca');
    await waitFor(`Boolean(document.getElementById('det-run'))`, 'alarme detail');
    const mixed = await evaluate(`({
        questions: document.querySelectorAll('.q-card').length,
        choice: document.querySelectorAll('.q-card .q-choice').length,
        noul: document.querySelectorAll('.q-card .q-noul').length,
        score: document.querySelectorAll('.q-card .q-score').length,
        criteria: document.querySelectorAll('.q-criteria').length,
        labels: {
            run: document.getElementById('det-run').textContent,
            state: Array.from(document.querySelectorAll('.det-col h3')).map((n) => n.textContent)
        }
    })`);
    assert.equal(mixed.questions, 18);
    assert.ok(mixed.choice > 0 && mixed.noul > 0 && mixed.score > 0, 'expected all three primitives');
    assert.ok(mixed.labels.state.includes('State (editable)'));
    assert.equal(mixed.labels.run, '▶ Run on ALR');
    const mixedStatus = await runDetail();
    assert.ok(mixedStatus.includes('15/15 labeled questions correct'), `mixed run: ${mixedStatus}`);
    const mixedResult = await evaluate(`({
        cards: document.querySelectorAll('#det-resultado .res-card').length,
        correct: document.querySelectorAll('#det-resultado .res-badge.correct').length,
        unlabeled: document.querySelectorAll('#det-resultado .res-badge.unlabeled').length,
        noulValues: document.querySelectorAll('#det-resultado .ans-value.pos, #det-resultado .ans-value.neg').length,
        probabilities: document.querySelectorAll('#det-resultado .prob-row').length,
        expected: document.querySelectorAll('#det-resultado .ans-value.expected-val').length,
        legendLines: document.querySelectorAll('#det-resultado .ans-line').length,
        raw: document.querySelector('#det-resultado details.raw-response pre')?.textContent || ''
    })`);
    assert.equal(mixedResult.cards, 18);
    assert.equal(mixedResult.correct, 15);
    assert.equal(mixedResult.unlabeled, 3);
    assert.ok(mixedResult.noulValues > 0, 'noul values missing');
    assert.ok(mixedResult.probabilities > 0, 'choice/score probability bars missing');
    assert.equal(mixedResult.expected, 15);
    assert.ok(mixedResult.legendLines > 0, 'score legend lines missing');
    assert.ok(mixedResult.raw.includes('"answers"'));
    await evaluate(`document.getElementById('kit-modal').click(); true`);
    await closeModal();

    // Schema-only model (smoke example without answer key).
    await openCard('vitrine-rosto');
    await waitFor(`Boolean(document.getElementById('det-run'))`, 'vitrine detail');
    const smokeInfo = await evaluate(`({
        chips: Array.from(document.querySelectorAll('.caso-chip')).map((n) => n.textContent),
        questions: document.querySelectorAll('.q-card').length
    })`);
    assert.equal(smokeInfo.chips.length, 1);
    assert.ok(smokeInfo.chips[0].includes('Schema example'));
    const smokeStatus = await runDetail();
    assert.ok(smokeStatus.startsWith('Done in') && smokeStatus.includes('example without answer key'),
        `smoke run: ${smokeStatus}`);
    const smokeResult = await evaluate(`({
        cards: document.querySelectorAll('#det-resultado .res-card').length,
        unlabeled: document.querySelectorAll('#det-resultado .res-badge.unlabeled').length,
        expected: document.querySelectorAll('#det-resultado .ans-value.expected-val').length
    })`);
    assert.equal(smokeResult.cards, smokeInfo.questions);
    assert.equal(smokeResult.unlabeled, smokeResult.cards);
    assert.equal(smokeResult.expected, 0);
    await evaluate(`document.getElementById('fechar-modal').click(); true`);
    await closeModal();

    // Optional full sweep: open all 100 cards and run every case in the real browser.
    const sweep = { models: 0, batches: 0, questions: 0, labeled: 0, works: 0 };
    if (fullSweep) {
        const catalog = await evaluate(`fetch('/api/v1/kit/catalog').then((r) => r.json())`);
        for (const summary of catalog.apps) {
            try {
                await openCard(summary.id);
                if (!summary.modelo) {
                    const notice = await evaluate(`document.querySelector('.detalhe-aviso')?.textContent || ''`);
                    assert.ok(notice.includes(`examples/kit-jev/apps/${summary.id}`),
                        'interactive notice must name the source folder');
                    assert.equal(await evaluate(`Boolean(document.getElementById('det-run'))`), false);
                    await evaluate(`document.getElementById('det-gateway-btn').click(); true`);
                    await waitFor(
                        `document.getElementById('det-gateway-out').textContent.includes('"provider": "ALR local"')`,
                        `gateway test ${summary.id}`,
                    );
                    const gatewayText = await evaluate(`document.getElementById('det-gateway-out').textContent`);
                    assert.ok(gatewayText.includes('"answers"') && gatewayText.includes('"cost": 0'),
                        `gateway test ${summary.id} missing answers`);
                    await evaluate(`document.getElementById('det-work-open').click(); true`);
                    await waitFor(
                        `(() => { const s = document.getElementById('work-status').textContent; return s.startsWith('Running at') || s.startsWith('Could not start'); })()`,
                        `managed work ${summary.id}`,
                        30000,
                    );
                    const status = await evaluate(`document.getElementById('work-status').textContent`);
                    assert.ok(status.startsWith('Running at'), `managed work ${summary.id} failed: ${status}`);
                    const frameUrl = await evaluate(`document.getElementById('work-frame').src`);
                    assert.ok(frameUrl.startsWith('http://127.0.0.1:'), `managed work ${summary.id} frame: ${frameUrl}`);
                    await evaluate(`document.getElementById('work-close').click(); true`);
                    await waitFor(`document.getElementById('work-overlay').hidden`, `close work ${summary.id}`);
                    await waitFor(
                        `fetch('/api/v1/kit/work/${summary.id}/status').then((r) => r.json()).then((d) => d.running === false)`,
                        `stop work ${summary.id}`,
                    );
                    sweep.works += 1;
                    await evaluate(`document.getElementById('fechar-modal').click(); true`);
                    await closeModal();
                    continue;
                }
                const detail = await evaluate(
                    `fetch('/api/v1/kit/app/${encodeURIComponent(summary.id)}').then((r) => r.json())`,
                );
                const batches = detail.casos.length
                    ? detail.casos.map((item) => ({ request: item.request, esperado: item.esperado || {} }))
                    : [{ request: detail.smoke, esperado: {} }];
                const chips = await evaluate(`document.querySelectorAll('.caso-chip').length`);
                assert.equal(chips, batches.length, 'case chip count mismatch');
                for (let idx = 0; idx < batches.length; idx++) {
                    if (idx > 0) {
                        await evaluate(`document.querySelectorAll('.caso-chip')[${idx}].click(); true`);
                        await waitFor(
                            `document.querySelectorAll('.caso-chip')[${idx}].classList.contains('ativo')`,
                            `case ${idx + 1} active`,
                        );
                    }
                    const qCount = Object.keys(batches[idx].request.questions || {}).length;
                    const labeled = Object.keys(batches[idx].esperado || {}).length;
                    const status = await runDetail();
                    assert.ok(status.startsWith('Done in'), `run failed: ${status}`);
                    const dom = await evaluate(`({
                        questions: document.querySelectorAll('.q-card').length,
                        cards: document.querySelectorAll('#det-resultado .res-card').length,
                        correct: document.querySelectorAll('#det-resultado .res-badge.correct').length,
                        incorrect: document.querySelectorAll('#det-resultado .res-badge.incorrect').length,
                        abstained: document.querySelectorAll('#det-resultado .res-badge.abstained').length,
                        unlabeled: document.querySelectorAll('#det-resultado .res-badge.unlabeled').length,
                        expected: document.querySelectorAll('#det-resultado .ans-value.expected-val').length,
                        raw: document.querySelector('#det-resultado details.raw-response pre')?.textContent || ''
                    })`);
                    assert.equal(dom.questions, qCount, 'question cards mismatch');
                    assert.equal(dom.cards, qCount, 'result cards mismatch');
                    assert.equal(dom.correct, labeled, 'correct badge mismatch');
                    assert.equal(dom.incorrect, 0, 'incorrect badge present');
                    assert.equal(dom.abstained, 0, 'abstained badge present');
                    assert.equal(dom.unlabeled, qCount - labeled, 'unlabeled badge mismatch');
                    assert.equal(dom.expected, labeled, 'answer-key value mismatch');
                    assert.ok(dom.raw.includes('"answers"'), 'raw response missing');
                    sweep.batches += 1;
                    sweep.questions += qCount;
                    sweep.labeled += labeled;
                }
                sweep.models += 1;
                await evaluate(`document.getElementById('fechar-modal').click(); true`);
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

    // Aggregate test-all from the browser session (session cookie, no bearer token).
    await setSearch('caixa-ferramenta');
    await evaluate(`document.getElementById('btn-testar').click(); true`);
    await waitFor(
        `(() => { const b = document.getElementById('btn-testar'); const s = document.getElementById('status').textContent; return !b.disabled && s.includes('83/83 models run'); })()`,
        'test-all completion',
        60000,
    );
    await waitFor(
        `document.querySelectorAll('#secoes .resultado.ok').length === 83 && document.getElementById('f-contagem').textContent === '1 of 100 apps'`,
        'test-all card results and filter reapply',
        10000,
    );
    const aggregate = await evaluate(`({
        status: document.getElementById('status').textContent,
        errorClass: document.getElementById('status').classList.contains('erro'),
        executed: document.getElementById('kpi-exec').textContent,
        primitives: document.getElementById('primitive-metrics').textContent,
        visible: Array.from(document.querySelectorAll('#secoes .app')).filter((n) => n.style.display !== 'none').map((n) => n.dataset.id),
        okCards: document.querySelectorAll('#secoes .resultado.ok').length,
        caixaResult: document.querySelector('#secoes .app[data-id="caixa-ferramenta"] .resultado')?.textContent || ''
    })`);
    assert.equal(aggregate.errorClass, false);
    assert.ok(aggregate.status.includes('83/83 models run') && !aggregate.status.includes('failures'),
        `test-all status: ${aggregate.status}`);
    assert.ok(aggregate.status.includes('1431/1431 decided') && aggregate.status.includes('0 abstentions'));
    assert.equal(aggregate.executed, '83/83 ok');
    assert.ok(aggregate.primitives.includes('CHOICE:') && aggregate.primitives.includes('NOUL:')
        && aggregate.primitives.includes('SCORE:'));
    assert.deepEqual(aggregate.visible, ['caixa-ferramenta'], 'search filter must survive test-all re-render');
    assert.equal(aggregate.okCards, 83);
    assert.ok(aggregate.caixaResult.includes('ALR ok'), 'card result missing after test-all');
    await setSearch('');
    assert.equal((await visibleIds()).length, 100);
    await waitFor(`document.getElementById('f-contagem').textContent === '100 of 100 apps'`, 'count reset');

    if (screenshotPath) {
        const shot = await send('Page.captureScreenshot', { format: 'png', captureBeyondViewport: true });
        writeFileSync(screenshotPath, Buffer.from(shot.data, 'base64'));
    }

    // Narrow mobile viewport: catalog and modal must stack without overflow.
    await send('Emulation.setDeviceMetricsOverride', {
        width: 390, height: 844, deviceScaleFactor: 1, mobile: true,
    });
    await send('Page.navigate', { url: `${url}/kit` });
    await waitFor(`document.querySelectorAll('#secoes .app').length === 100`, 'mobile catalog');
    await waitFor(`document.getElementById('f-contagem').textContent === '100 of 100 apps'`, 'mobile count');
    const mobile = await evaluate(`({
        width: window.innerWidth,
        scrollWidth: document.documentElement.scrollWidth,
        cardWidth: document.querySelector('#secoes .app').getBoundingClientRect().width
    })`);
    assert.ok(mobile.width <= 400, `unexpected mobile viewport: ${mobile.width}`);
    assert.ok(mobile.scrollWidth <= mobile.width + 1,
        `mobile horizontal overflow: ${mobile.scrollWidth} > ${mobile.width}`);
    assert.ok(mobile.cardWidth <= mobile.width, 'mobile card wider than viewport');
    await openCard('caixa-ferramenta');
    await waitFor(`Boolean(document.getElementById('det-run'))`, 'mobile detail');
    const mobileModal = await evaluate(`({
        panelWidth: document.querySelector('.modal-panel').getBoundingClientRect().width,
        stateWidth: document.getElementById('det-state').getBoundingClientRect().width,
        columns: getComputedStyle(document.querySelector('.det-grid')).gridTemplateColumns.trim().split(/\s+/).length
    })`);
    assert.ok(mobileModal.panelWidth <= 390, `mobile modal overflow: ${mobileModal.panelWidth}`);
    assert.ok(mobileModal.stateWidth > 150, 'mobile state editor too narrow');
    assert.equal(mobileModal.columns, 1, `mobile modal grid columns: ${mobileModal.columns}`);
    const mobileStatus = await runDetail();
    assert.ok(mobileStatus.includes('1/1 labeled questions correct'), `mobile run: ${mobileStatus}`);
    await evaluate(`document.getElementById('fechar-modal').click(); true`);
    await closeModal();
    await send('Emulation.clearDeviceMetricsOverride');

    assert.deepEqual(browserErrors, [], `browser errors: ${browserErrors.join(' | ')}`);
    console.log(JSON.stringify({
        cards: 100,
        filters: { models: 83, examples: 49, answerKey: 42 },
        examples: { caixa: 6, alarme: 18, smokeOnly: smokeInfo.questions },
        fullSweep: fullSweep ? sweep : 'skipped (use --full)',
        mobile: '390x844 ok',
        aggregate: {
            executed: aggregate.executed,
            labeled: '1431/1431',
            failures: 0,
            okCards: aggregate.okCards,
        },
        browserErrors: 0,
    }, null, 2));
    console.log('KIT JEV PLAYGROUND BROWSER CHECK PASSED');
} finally {
    if (socket) socket.close();
    browser.kill();
}
