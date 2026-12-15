/**
 * ALR Multi-Asset Live Quantitative Trading Desk Launcher
 * 
 * Garante que o backend real em Rust esteja rodando com a API REST ativa
 * before opening Google Chrome:
 * 1. Checks whether http://127.0.0.1:3800/api/v1/desk/status returns valid JSON.
 * 2. If the port is already in use, wait for synchronization instead of colliding with errorr 10048.
 * 3. If it is not running, start the Rust executable (target/debug/alr.exe trading-desk).
 * 4. Waits for confirmation that the assets have loaded.
 * 5. Abre a janela do Google Chrome via Puppeteer.
 */

const http = require('http');
const net = require('net');
const fs = require('fs');
const path = require('path');
const { spawn } = require('child_process');
const puppeteer = require('puppeteer');

const PORT = 3800;

function checkBackendStatus(port) {
    return new Promise((resolve) => {
        const req = http.get(`http://127.0.0.1:${port}/api/v1/desk/status`, (res) => {
            const isJson = (res.headers['content-type'] || '').includes('application/json');
            if (res.statusCode === 200 && isJson) {
                let body = '';
                res.on('data', chunk => body += chunk);
                res.on('end', () => {
                    try {
                        const parsed = JSON.parse(body);
                        resolve(parsed && (Array.isArray(parsed.assets) || parsed.total_portfolio_value != null));
                    } catch (_) {
                        resolve(false);
                    }
                });
            } else {
                resolve(false);
            }
        });
        req.on('error', () => resolve(false));
        req.setTimeout(2500, () => {
            req.abort();
            resolve(false);
        });
    });
}

function checkPortInUse(port) {
    return new Promise((resolve) => {
        const socket = new net.Socket();
        socket.setTimeout(1000);
        socket.on('connect', () => {
            socket.destroy();
            resolve(true);
        });
        socket.on('timeout', () => {
            socket.destroy();
            resolve(false);
        });
        socket.on('error', () => {
            resolve(false);
        });
        socket.connect(port, '127.0.0.1');
    });
}

function delay(ms) {
    return new Promise(resolve => setTimeout(resolve, ms));
}

async function main() {
    console.log("=============================================================================");
    console.log("       ALR MULTI-ASSET LIVE QUANTITATIVE TRADING DESK (BINANCE TESTNET)      ");
    console.log("=============================================================================");
    
    // Garante pasta logs/
    const logsDir = path.join(__dirname, '..', 'logs');
    if (!fs.existsSync(logsDir)) {
        fs.mkdirSync(logsDir, { recursive: true });
    }
    const logFilePath = path.join(logsDir, 'trading_desk.log');
    const logStream = fs.createWriteStream(logFilePath, { flags: 'a' });

    console.log(`[1/3] Checking whether the ALR Rust backend is already active na porta ${PORT}...`);
    let isRunning = await checkBackendStatus(PORT);
    let portInUse = !isRunning ? await checkPortInUse(PORT) : true;

    if (!isRunning && portInUse) {
        console.log(`  -> Port ${PORT} is already open in an existing process. Waiting for synchronization...`);
        const maxWaitMs = 15000;
        const startTime = Date.now();
        while (!isRunning && (Date.now() - startTime) < maxWaitMs) {
            await delay(1000);
            isRunning = await checkBackendStatus(PORT);
            if (isRunning) break;
            process.stdout.write('.');
        }
        console.log('');
    }

    let child = null;
    if (!isRunning) {
        // If the port is still occupied by a process that did not respond to the API
        if (portInUse) {
            console.error(`\n❌ ERRORR: Port ${PORT} is occupied by a process other than the Trading Desk.`);
            console.error(`Stop the process on port ${PORT} or choose another port before continuing.`);
            return;
        }

        console.log(`[2/3] Backend not detected. Starting the ALR Rust process na Binance Spot Testnet...`);

        const rootDir = path.join(__dirname, '..');
        const exePath = path.join(rootDir, 'target', 'debug', 'alr.exe');
        
        if (fs.existsSync(exePath)) {
            console.log(`  -> Running binary: ${exePath} trading-desk --port ${PORT} --exchange binance`);
            child = spawn(exePath, ['trading-desk', '--port', String(PORT), '--exchange', 'binance'], {
                cwd: rootDir,
                stdio: ['ignore', 'pipe', 'pipe']
            });
        } else {
            console.log(`  -> Building and running: cargo run -p alr-cli -- trading-desk --port ${PORT} --exchange binance`);
            child = spawn('cargo', ['run', '-p', 'alr-cli', '--', 'trading-desk', '--port', String(PORT), '--exchange', 'binance'], {
                cwd: rootDir,
                stdio: ['ignore', 'pipe', 'pipe'],
                shell: true
            });
        }

        child.stdout.on('data', data => {
            process.stdout.write(data);
            logStream.write(data);
        });

        child.stderr.on('data', data => {
            process.stderr.write(data);
            logStream.write(data);
        });

        child.on('error', err => {
            console.error('Errorr starting the Rust process:', err);
            logStream.write(`[ERRORR] Failed to start the Rust process: ${err.message}\n`);
        });

        console.log(`  Waiting for the Axum server and Binance API to respond na porta ${PORT}...`);
        const maxWaitMs = 30000;
        const startTime = Date.now();
        while (!isRunning && (Date.now() - startTime) < maxWaitMs) {
            await delay(1000);
            isRunning = await checkBackendStatus(PORT);
            if (isRunning) break;
            process.stdout.write('.');
        }
        console.log('');
    }

    const cleanup = () => {
        if (child && !child.killed) {
            try {
                child.kill('SIGINT');
            } catch (_) {}
        }
    };
    process.on('SIGINT', () => {
        cleanup();
        process.exit(0);
    });
    process.on('SIGTERM', () => {
        cleanup();
        process.exit(0);
    });

    if (!isRunning) {
        console.error(`\n❌ ERROR: The Rust backend did not return JSON on port ${PORT} after 30 seconds.`);
        console.error(`Verifique os logs detalhados em: ${logFilePath}`);
        console.error(`You can start it manually from a terminal with:`);
        console.error(`  cargo run -p alr-cli -- trading-desk --port ${PORT} --exchange binance\n`);
        cleanup();
        return;
    }

    console.log(`[3/3] ✓ Backend Rust ALR 100% ONLINE e validado na porta ${PORT}!`);
    console.log(`Abrindo Cockpit Interativo no Google Chrome...`);

    try {
        const browser = await puppeteer.launch({
            headless: false,
            defaultViewport: null,
            args: ['--start-maximized', '--no-sandbox']
        });

        const page = await browser.newPage();
        await page.goto(`http://127.0.0.1:${PORT}`, { waitUntil: 'networkidle2' });
        console.log("✓ Interactive cockpit opened on your screen with live Binance Spot Testnet data!");
    } catch (err) {
        console.warn("Puppeteer could not start the browser automatically:", err.message);
        console.log(`Open directly in your browser: http://127.0.0.1:${PORT}`);
    }
}

main();
