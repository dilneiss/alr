import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';
import { test } from 'node:test';

// Execute the exact game script embedded in the server, with deterministic
// clocks and a minimal DOM/canvas. No network, real timers, or trained model is
// needed for lifecycle tests. Engine responses can be controlled independently.
const source = readFileSync(new URL('../crates/alr-cli/src/playground_server.rs', import.meta.url), 'utf8');
const start = source.indexOf('        // currentGame initialized at top-level');
const end = source.indexOf('        window.triggerMouseAction', start);
assert.ok(start > 0 && end > start);
const arena = source.slice(start, end);
const htmlStart = source.indexOf('pub fn render_playground_html()');
const html = source.slice(htmlStart);
for (const script of html.matchAll(/<script(?:\s[^>]*)?>([\s\S]*?)<\/script>/g)) {
    if (script[1].trim()) new vm.Script(script[1]); // Entire page JS syntax.
}

function setup() {
    let nextId = 0;
    const timers = new Map();
    const nodes = new Map();
    const canvasText = [];
    const fakeCanvas = new Proxy({}, {
        get(target, key) {
            if (key === 'fillText') return value => canvasText.push(String(value));
            if (key in target) return target[key];
            if (key === 'createLinearGradient' || key === 'createRadialGradient') return () => ({ addColorStop() {} });
            return () => {};
        },
    });
    function element(id) {
        if (!nodes.has(id)) nodes.set(id, {
            textContent: '', innerHTML: '', hidden: false, disabled: false, style: {},
            listeners: {}, classList: { toggle() {}, contains: () => true },
            addEventListener(type, cb) { this.listeners[type] = cb; },
            setAttribute() {}, getContext: () => fakeCanvas,
        });
        return nodes.get(id);
    }
    const sandbox = {
        document: { getElementById: element, querySelectorAll: () => [], addEventListener() {} },
        performance: { now: () => 0 },
        setTimeout(fn, ms) { const id = ++nextId; timers.set(id, { fn, ms }); return id; },
        clearTimeout(id) { timers.delete(id); },
        highlightActiveSubmenuItem() {},
        currentGame: 'snake',
        fetch: async () => { throw Error('unexpected engine request'); },
        console,
    };
    sandbox.window = sandbox;
    const ctx = vm.createContext(sandbox);
    vm.runInContext(arena, ctx);
    const run = code => vm.runInContext(code, ctx);
    return { run, nodes, timers, canvasText, sandbox, element, select(game) {
        run(`currentGame = '${game}'; initGameCanvas(currentGame); gameMode = 'human';`);
    }, expectEnded() {
        assert.equal(run('gameFinished'), true);
        assert.equal(run('gameRunning'), false);
        assert.equal(element('game-result-banner').hidden, false);
        assert.ok(element('game-result-banner').textContent.length > 5);
        assert.equal(element('btn-game-step').disabled, true);
        assert.equal(timers.size, 0);
    } };
}

test('English game interface, controls, and default no automatic retry', () => {
    const a = setup();
    assert.doesNotMatch(html, /btn-speed-pill|speed-control-group|gameSpeedMultiplier/);
    assert.equal(a.run('autoRetry'), false);
    const gameKeys = ['snake', 'dino', 'pong', 'cards', 'bomberman', 'fps', 'worms', 'tetris'];
    for (const key of gameKeys) {
        a.run(`renderGameControls('${key}')`);
        assert.ok(a.element('tel-game-controls').innerHTML.length > 0);
        assert.doesNotMatch(a.element('tel-game-controls').innerHTML, /Espaço|Jogador|raquete|mover|pular|agachar|ângulo|peça/i);
    }
});

test('Pong preserves scores between points and declares the seventh point', () => {
    const a = setup();
    a.select('pong');
    for (let score = 1; score <= 7; score++) {
        a.run('pongBall = {x: 561, y: 10, vx: 8, vy: 0}; updatePong();');
        assert.equal(a.run('pongScoreL'), score);
        assert.equal(a.run('gameFinished'), score === 7);
    }
    a.expectEnded();
    assert.match(a.element('game-result-banner').textContent, /Blue wins.*7:0/);
    assert.match(a.element('tel-game-score').textContent, /7 \(Blue\)/);
    a.run('switchGame("pong")'); // Re-selecting does not reset the match.
    assert.equal(a.run('pongScoreL'), 7);
});

test('Pong detects fast paddle crossing once, only on the inbound path', () => {
    const a = setup();
    a.select('pong');
    a.run('pongPaddleL = 180; pongBall = {x: 45, y: 210, vx: -36, vy: 0}; updatePong();');
    assert.ok(a.run('pongBall.vx > 0'));
    assert.equal(a.run('pongRally'), 1);
    a.run('updatePong()');
    assert.equal(a.run('pongRally'), 1);
});

test('Snake collision and Dino collision stop the game with a result', () => {
    const a = setup();
    a.select('snake');
    a.run('snake = [{x: 0,y: 0},{x: 0,y: 1},{x: 0,y: 2}]; snakeDir = {x: -1,y: 0}; updateSnake();');
    a.expectEnded();
    a.select('dino');
    a.run('obstacles = [{x: 118, w: 24, h: 44, type: "cactus"}]; updateDino();');
    a.expectEnded();
    assert.match(a.element('game-result-banner').textContent, /obstacle collision/);
});

test('Blackjack settles exactly once and retains the bankroll for the next hand', () => {
    const a = setup();
    a.select('cards');
    a.run('bjPlayerCards = [10,10]; bjDealerCards = [10,7]; resolveDealerHand();');
    a.expectEnded();
    assert.equal(a.run('bjChips'), 1100);
    assert.equal(a.run('bjRoundsPlayed'), 1);
    a.run('updateBlackjackAutoplay(); updateBlackjackAutoplay();');
    assert.equal(a.run('bjChips'), 1100);
    a.run('beginNextGame(); stopGameLoop();');
    assert.equal(a.run('bjRoundsPlayed'), 2);
    assert.equal(a.run('bjChips'), 1100);
    assert.equal(a.run('gameFinished'), false);
    a.run('bjChips = 50; bjPlayerCards = [10,7]; bjDealerCards = [10,10]; resolveDealerHand();');
    a.expectEnded();
    assert.equal(a.run('bjChips'), 0);
    assert.match(a.element('game-result-banner').textContent, /Bankroll exhausted/);
});

test('Bomberman enemy collision, blast death, and victory are terminal', () => {
    const a = setup();
    a.select('bomberman');
    a.run('bmEnemies = [{x: bmPlayer.x, y: bmPlayer.y, dir: 0}]; updateBomberman();');
    a.expectEnded();
    a.select('bomberman');
    a.run('bmEnemies = []; bmBombs = [{x: bmPlayer.x, y: bmPlayer.y, timer: 1}]; updateBomberman();');
    a.expectEnded();
    a.select('bomberman');
    a.run('bmPlayer.x=1; bmPlayer.y=1; bmEnemies=[{x: 3,y: 3,dir: 0}]; bmBombs=[{x: 3,y: 3,timer: 1}]; updateBomberman();');
    a.expectEnded();
    assert.match(a.element('game-result-banner').textContent, /Victory/);
});

test('Bomberman enemy spawns are walkable and a move into an enemy ends the game', () => {
    const a = setup();
    a.select('bomberman');
    assert.equal(a.run('bmEnemies.every(e => bmMap[e.y][e.x] === 0 && bmMap[e.y][e.x+e.dir] === 0)'), true);
    a.run('gameMode="ai"; bmPlayer={x:1,y:1,alive:true,cooldown:0}; bmMap[1][2]=0; bmEnemies=[{x:2,y:1,dir:1}]; engineDecision={action:"MOVE_RIGHT"}; updateBomberman();');
    a.expectEnded();
    assert.match(a.element('game-result-banner').textContent, /caught by an enemy/);
});

test('Worms ends on zero HP, Tetris ends on a full spawn area', () => {
    const a = setup();
    a.select('worms');
    a.run('wormR.hp=35; wormsMissile = {x: wormR.x,y: wormsTerrain[wormR.x],vx: 0,vy: 1,trail: []}; updateWorms();');
    a.expectEnded();
    assert.equal(a.run('wormR.hp'), 0);
    a.select('tetris');
    a.run('tetrisGrid[0].fill(1); tetrisNext = {shape:[[1,1]],x:3,y:0,color:"#fff"}; tetrisPiece.y=18; settleTetrisPiece();');
    // Full rows are legitimately cleared, so use a non-full spawn blocker.
    if (!a.run('gameFinished')) {
        a.run('tetrisGrid[0][3]=1; tetrisNext = {shape:[[1]],x:3,y:0,color:"#fff"}; tetrisPiece.y=18; settleTetrisPiece();');
    }
    a.expectEnded();
    assert.match(a.element('game-result-banner').textContent, /board is full/);
});

test('FPS declares its target goal and ammunition exhaustion', () => {
    const a = setup();
    // Test the actual result policy separately from WebGL availability.
    a.run('currentGame = "fps"; threeKills = FPS_TARGET_GOAL; threeAmmo = 0; finishFpsIfNeeded();');
    a.expectEnded();
    assert.match(a.element('game-result-banner').textContent, /Victory/);
    a.run('gameFinished = false; threeKills = 3; threeAmmo = 0; finishFpsIfNeeded();');
    a.expectEnded();
    assert.match(a.element('game-result-banner').textContent, /ammunition exhausted/);
});

test('FPS executes the Rust aim angles without spending ammunition', () => {
    const a = setup();
    a.run('currentGame = "fps"; threeCamera = {rotation:{x:0,y:0},updateMatrixWorld(){}}; threeAmmo=30; engineDecision={action:"AIM",payload:{target_id:7,yaw:2.8,pitch:0.12}}; applyFpsEngineAction();');
    assert.ok(Math.abs(a.run('threeCamera.rotation.y') - (2.8 - Math.PI)) < 1e-10);
    assert.equal(a.run('threeCamera.rotation.x'), 0.12);
    assert.equal(a.run('threeAmmo'), 30);
    assert.equal(a.run('threeKills'), 0);
});

test('Tetris game-over response stops descent without modifying the board', () => {
    const a = setup();
    a.select('tetris');
    const before = a.run('JSON.stringify(tetrisGrid)');
    a.run('gameMode="ai"; engineDecision={action:"GAME_OVER",payload:{reason:"no_legal_placement"}}; updateTetris();');
    a.expectEnded();
    assert.equal(a.run('JSON.stringify(tetrisGrid)'), before);
    assert.match(a.element('game-result-banner').textContent, /no legal placement/);
});

test('Tetris rejects a colliding plan without locking or moving the piece', () => {
    const a = setup();
    a.select('tetris');
    a.run('tetrisGrid[0][0]=1; gameMode="ai"; engineDecision={action:"PLACE",payload:{rotation:[[1,1],[1,1]],column:0}};');
    const before = a.run('JSON.stringify({piece:tetrisPiece,grid:tetrisGrid})');
    a.run('updateTetris();');
    assert.equal(a.run('JSON.stringify({piece:tetrisPiece,grid:tetrisGrid})'), before);
    assert.equal(a.run('gameRunning'), false);
    assert.match(a.element('tel-game-shield').textContent, /Invalid Tetris placement/);
});

test('Tetris executes only the first legal move before gravity, never teleports', () => {
    const a = setup();
    a.select('tetris');
    a.run('tetrisPiece={shape:[[1,1],[1,1]],x:3,y:0,color:"#fff"}; gameMode="ai"; engineDecision={action:"PLACE",payload:{rotation:[[1,1],[1,1]],column:0,drop_y:18,steps:["MOVE_LEFT","MOVE_LEFT","MOVE_LEFT"]}}; updateTetris();');
    assert.equal(a.run('tetrisPiece.x'), 2);
    assert.equal(a.run('tetrisPiece.y'), 1);
    a.run('tetrisGrid[1][1]=1;');
    const before = a.run('JSON.stringify({piece:tetrisPiece,grid:tetrisGrid})');
    a.run('updateTetris();');
    assert.equal(a.run('JSON.stringify({piece:tetrisPiece,grid:tetrisGrid})'), before);
    assert.match(a.element('tel-game-shield').textContent, /Invalid Tetris placement/);
});

test('Retry is opt-in, scheduled once, and cancelled on switching or disabling', () => {
    const a = setup();
    a.select('pong');
    a.run('autoRetry=true; finishGame("Final result"); finishGame("Duplicate result");');
    assert.equal(a.timers.size, 1);
    assert.match(a.element('game-result-banner').textContent, /Final result/);
    const stale = [...a.timers.values()][0].fn;
    a.run('switchGame("snake");');
    assert.equal(a.timers.size, 0);
    stale();
    assert.equal(a.run('currentGame'), 'snake');
    assert.equal(a.run('gameFinished'), false);
    a.run('finishGame("Another result");');
    a.element('btn-game-auto-retry').listeners.click();
    assert.equal(a.timers.size, 0);
    assert.equal(a.run('autoRetry'), false);
});

test('A delayed engine response after reset cannot move or overwrite a new match', async () => {
    const a = setup();
    a.select('pong');
    let respond;
    a.sandbox.fetch = () => new Promise(resolve => { respond = resolve; });
    const pending = a.run('gameMode = "ai"; gameLoopTick()');
    a.run('initGameCanvas("pong");');
    const before = a.run('JSON.stringify(pongBall)');
    respond({ ok: true, json: async () => ({action: 'UP', engine: 'test', payload: {right_action: 'DOWN'}}) });
    await pending;
    assert.equal(a.run('JSON.stringify(pongBall)'), before);
    assert.equal(a.run('gameSteps'), 0);
    assert.notEqual(a.element('tel-game-engine').textContent, 'test');
});

test('live Rust HTTP: autonomous renderer ticks and Worms match', {skip: !process.env.ALR_TEST_GAME_API}, async () => {
    const base = process.env.ALR_TEST_GAME_API;
    for (const game of ['snake', 'dino', 'pong', 'cards', 'bomberman', 'tetris', 'worms']) {
        const a = setup();
        let requests = 0;
        let predictedImpact = null;
        a.sandbox.fetch = async (path, options) => {
            requests++;
            const response = await fetch(base + path, options);
            assert.equal(response.status, 200, game);
            const result = await response.json();
            assert.equal(result.game, game);
            assert.ok(result.engine && result.action);
            if (game === 'worms') predictedImpact = result.payload.impact_x;
            return {ok: true, json: async () => result};
        };
        // Reproducible random sequence for each independent simulation.
        a.run('let rngState = 42; Math.random = () => { rngState = (Math.imul(rngState,1664525)+1013904223)>>>0; return rngState/4294967296; };');
        a.select(game);
        a.run('gameMode="ai";');
        const limit = game === 'worms' ? 1600 : 240;
        for (let tick = 0; tick < limit && !a.run('gameFinished'); tick++) {
            const before = game === 'worms' ? a.run('wormsMissile !== null') : false;
            const turn = game === 'worms' ? a.run('wormsTurn') : '';
            const hp = game === 'worms' ? a.run('wormsTurn==="L" ? wormR.hp : wormL.hp') : 0;
            await a.run('gameLoopTick()');
            assert.doesNotMatch(a.element('tel-game-shield').textContent, /engine unavailable/i, game);
            if (game === 'worms' && before && !a.run('wormsMissile !== null')) {
                assert.notEqual(predictedImpact, null);
                const expectedHit = Math.abs(predictedImpact - (turn === 'L' ? 470 : 70)) < 42;
                assert.equal(a.run(turn === 'L' ? 'wormR.hp' : 'wormL.hp'), Math.max(0, hp - (expectedHit ? 35 : 0)));
            }
        }
        assert.ok(requests > 0, game);
        if (game === 'worms') {
            assert.equal(a.run('gameFinished'), true, 'Worms did not finish within the tick budget');
            assert.match(a.element('game-result-banner').textContent, /Battle ended/);
        }
        console.log(`Live ${game}: ${a.run('gameSteps')} ticks, ${requests} HTTP decisions, terminal=${a.run('gameFinished')}`);
    }
});

test('live Rust HTTP: Bomberman verified bomb placement across deterministic maps', {skip: !process.env.ALR_TEST_GAME_API}, async () => {
    const base = process.env.ALR_TEST_GAME_API;
    for (const seed of [7, 42, 104, 2026]) {
        const a = setup();
        let planted = 0;
        let decisions = 0;
        a.sandbox.fetch = async (path, options) => {
            const response = await fetch(base + path, options);
            assert.equal(response.status, 200);
            const result = await response.json();
            decisions++;
            if (result.action === 'PLACE_BOMB') {
                assert.equal(result.payload.escape_verified, true);
                planted++;
            }
            return {ok:true, json:async () => result};
        };
        a.run(`let rngState = ${seed}; Math.random = () => { rngState = (Math.imul(rngState,1664525)+1013904223)>>>0; return rngState/4294967296; };`);
        a.select('bomberman');
        a.run('gameMode="ai";');
        for (let tick = 0; tick < 600 && !a.run('gameFinished'); tick++) {
            await a.run('gameLoopTick()');
            assert.doesNotMatch(a.element('tel-game-shield').textContent, /engine unavailable/i);
        }
        assert.ok(planted > 0, 'policy must attempt useful bombs');
        assert.doesNotMatch(a.element('game-result-banner').textContent, /caught in the blast/i);
        console.log(`Bomberman seed=${seed}: ticks=${decisions}, bombs=${planted}, score=${a.run('gameScore')}, enemies=${a.run('bmEnemies.length')}, terminal=${a.run('gameFinished')}`);
    }
});

test('live Rust HTTP: Tetris reachable plans replay against the renderer', {skip: !process.env.ALR_TEST_GAME_API}, async () => {
    const base = process.env.ALR_TEST_GAME_API;
    for (const seed of [7, 42, 104]) {
        const a = setup();
        let verified = 0;
        let locks = 0;
        a.sandbox.fetch = async (path, options) => {
            const response = await fetch(base + path, options);
            assert.equal(response.status, 200);
            const result = await response.json();
            if (result.action === 'PLACE') {
                const plan = result.payload;
                assert.ok(plan.steps.length > 0 && plan.steps.length <= 20);
                const landing = a.run(`(() => {
                    let {x,y,shape} = tetrisPiece;
                    const steps = ${JSON.stringify(plan.steps)};
                    for(let i=0;i<steps.length;i++){
                        const move = steps[i];
                        if(move === 'MOVE_LEFT') x--;
                        else if(move === 'MOVE_RIGHT') x++;
                        else if(move === 'ROTATE') shape = rotateTetrisShape(shape);
                        else if(move !== 'STAY') throw Error('Unknown movement');
                        if(checkTetrisCollision(x,y,shape)) throw Error('Colliding movement');
                        const locked = checkTetrisCollision(x,y+1,shape);
                        if(locked !== (i === steps.length-1)) throw Error('Unexpected locking tick');
                        if(!locked) y++;
                    }
                    return JSON.stringify({x,y,shape});
                })()`);
                assert.deepEqual(JSON.parse(landing), {x:plan.column,y:plan.drop_y,shape:plan.rotation});
                verified++;
            } else {
                assert.equal(result.action, 'GAME_OVER');
            }
            return {ok:true, json:async () => result};
        };
        a.run(`let rngState = ${seed}; Math.random = () => { rngState = (Math.imul(rngState,1664525)+1013904223)>>>0; return rngState/4294967296; };`);
        a.select('tetris');
        a.run('gameMode="ai";');
        for(let tick=0;tick<600 && !a.run('gameFinished');tick++){
            const piece = a.run('tetrisPiece');
            await a.run('gameLoopTick()');
            assert.doesNotMatch(a.element('tel-game-shield').textContent, /engine unavailable/i);
            if(a.run('tetrisPiece') !== piece) locks++;
        }
        assert.ok(verified > 0 && locks > 0);
        assert.ok(a.run('gameScore') > 0, 'policy should clear lines');
        console.log(`Tetris seed=${seed}: verified=${verified}, locks=${locks}, score=${a.run('gameScore')}, terminal=${a.run('gameFinished')}`);
    }
});

test('live Rust HTTP: Snake fills the entire board without collisions', {skip: !process.env.ALR_TEST_GAME_API || process.env.ALR_FULL_SNAKE !== '1'}, async () => {
    const a = setup();
    const base = process.env.ALR_TEST_GAME_API;
    let requests = 0;
    a.sandbox.fetch = async (path, options) => {
        const response = await fetch(base + path, options);
        assert.equal(response.status, 200);
        const result = await response.json();
        requests++;
        return {ok:true, json:async () => result};
    };
    a.run('let rngState = 42; Math.random = () => { rngState = (Math.imul(rngState,1664525)+1013904223)>>>0; return rngState/4294967296; };');
    a.select('snake');
    a.run('gameMode="ai"; drawGameFrame = () => {};');
    const limit = 585 * 588;
    for(let tick=0;tick<limit && !a.run('gameFinished');tick++){
        await a.run('gameLoopTick()');
        assert.doesNotMatch(a.element('tel-game-shield').textContent, /engine unavailable/i);
        assert.equal(a.run('new Set(snake.map(s=>s.x+","+s.y)).size'), a.run('snake.length'));
        if ((tick + 1) % 10000 === 0) {
            console.log(`Snake progress: ${tick + 1} decisions, ${a.run('snake.length')}/588 cells`);
        }
    }
    assert.equal(a.run('snakeWon'), true);
    assert.equal(a.run('snake.length'), 588);
    assert.equal(a.run('gameScore'), 5850);
    assert.equal(a.run('gameFinished'), true);
    assert.equal(a.run('food'), null);
    console.log(`Snake completed: ${requests} HTTP decisions, 588/588 cells, score=5850`);
});
