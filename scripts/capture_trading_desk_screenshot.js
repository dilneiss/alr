const puppeteer = require('puppeteer');
const path = require('path');

async function capture() {
console.log("Starting Puppeteer to capture a high-resolution screenshot...");
    const browser = await puppeteer.launch({
        headless: 'new',
        args: ['--no-sandbox', '--disable-setuid-sandbox', '--disable-gpu']
    });

    const page = await browser.newPage();
    await page.setViewport({ width: 1440, height: 960, deviceScaleFactor: 2 });
    
console.log("Navigating to http://localhost:3800...");
    await page.goto('http://localhost:3800', { waitUntil: 'networkidle0', timeout: 15000 });

    // Wait 3 seconds for quotes and the candlestick chart to render on the canvas
    await new Promise(r => setTimeout(r, 3500));

    const outPathPng = path.join(__dirname, '..', 'static', 'trading_desk.png');
    const outPathWebp = path.join(__dirname, '..', 'static', 'trading_desk.webp');

    await page.screenshot({ path: outPathPng, type: 'png' });
    console.log(`✓ PNG screenshot saved to: ${outPathPng}`);

    try {
        await page.screenshot({ path: outPathWebp, type: 'webp', quality: 90 });
        console.log(`✓ WebP screenshot saved to: ${outPathWebp}`);
    } catch (_) {}

    await browser.close();
    console.log("Capture completed successfully!");
}

capture().catch(err => {
    console.error("Error ao capturar screenshot:", err);
    process.exit(1);
});
