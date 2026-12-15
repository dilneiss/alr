const puppeteer = require('puppeteer');
const path = require('path');

async function capture() {
    console.log("Starting Puppeteer to capture o Dual-Sidebar layout with an executed decision and DAG...");
    const browser = await puppeteer.launch({
        headless: 'new',
        args: ['--no-sandbox', '--disable-setuid-sandbox']
    });

    const page = await browser.newPage();
    await page.setViewport({ width: 1568, height: 945 });

    console.log("Navigating to the Playground...");
    await page.goto('http://localhost:3000', { waitUntil: 'networkidle2', timeout: 30000 });

    await page.waitForSelector('.primary-icon-dock', { timeout: 10000 });
    await page.waitForSelector('.secondary-submenu-bar', { timeout: 10000 });
    await new Promise(r => setTimeout(r, 1000));

// Click "Run decision" to populate the right-hand column with the DAG reasoning graph and metrics.
    console.log("Running a typed decision (System 1)...");
    await page.click('#btn-run');
    await new Promise(r => setTimeout(r, 1200));

// 1. Main screenshot (decisions with a vertical reasoning graph and dual sidebar).
    const outHero = path.join(__dirname, '..', 'static', 'playground-dual-sidebar-hero.png');
    await page.screenshot({ path: outHero });
    console.log("Screenshot do layout Dual-Sidebar com decision salvo em:", outHero);

    const outMainHero = path.join(__dirname, '..', 'static', 'playground-hero.png');
    await page.screenshot({ path: outMainHero });
    console.log("Screenshot atualizado de playground-hero.png salvo em:", outMainHero);

    await browser.close();
console.log("Captures completed successfully!");
}

capture().catch(err => {
    console.error("Error ao capturar screenshot do Dual-Sidebar:", err);
    process.exit(1);
});
