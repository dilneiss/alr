const http = require('http');
const fs = require('fs');
const path = require('path');
const puppeteer = require('puppeteer');

const PORT = 3456;

// 1. Start a simple local static server to serve the chat.
const server = http.createServer((req, res) => {
    const waPath = path.join(__dirname, '..', 'static', 'whatsapp_support.html');
    const fallbackPath = path.join(__dirname, '..', 'static', 'chat.html');
    const targetFile = fs.existsSync(waPath) ? waPath : fallbackPath;

    fs.readFile(targetFile, (err, data) => {
        if (err) {
            res.writeHead(500);
  return res.end("Error loading the WhatsApp interface");
        }
        res.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8' });
        res.end(data);
    });
});

server.listen(PORT, async () => {
    console.log("==========================================================");
    console.log(`    ALR LIVE SUPPORT CHAT RUNNER (GOOGLE CHROME WINDOW)    `);
    console.log("==========================================================");
console.log(`Local server ready at http://localhost:${PORT}`);
console.log("Opening the conversation window in Google Chrome...");

    const browser = await puppeteer.launch({
        headless: false,
        defaultViewport: null,
        args: ['--start-maximized']
    });

    const page = await browser.newPage();
    await page.goto(`http://localhost:${PORT}`, { waitUntil: 'networkidle2' });
    console.log("Janela de conversa aberta on your screen! Pode interagir ao vivo.");
});
