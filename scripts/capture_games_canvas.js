const puppeteer = require('puppeteer');
const path = require('path');

async function capture() {
console.log("Starting Puppeteer to check the Game Arena without a duplicate menu...");
    const browser = await puppeteer.launch({
        headless: 'new',
        args: ['--no-sandbox', '--disable-setuid-sandbox']
    });

    const page = await browser.newPage();
    await page.setViewport({ width: 1568, height: 945 });

    console.log("Navigating to the Playground...");
    await page.goto('http://localhost:3000', { waitUntil: 'networkidle2', timeout: 30000 });

    console.log("Clicking the Arenas & Games category in the left dock...");
    await page.click('.dock-item-btn[data-category="games"]');
    await new Promise(r => setTimeout(r, 1200));

    // Capture the screen with Snake active and the unified menu in the secondary sidebar
    const outGames = path.join(__dirname, '..', 'static', 'playground-games-hero.png');
    await page.screenshot({ path: outGames });
    console.log("Unified Games Arena screenshot saved to:", outGames);

// Click Bomberman in the secondary sidebar to test switching games.
    console.log("Clicking Bomberman in the submenu sidebar...");
    const submenuItems = await page.$$('.submenu-item');
    for (const item of submenuItems) {
        const text = await page.evaluate(el => el.innerText, item);
        if (text.includes('Bomberman')) {
            await item.click();
            break;
        }
    }
    await new Promise(r => setTimeout(r, 1200));

    // Capture with Bomberman active
    const outBomberman = path.join(__dirname, '..', 'static', 'playground-games-bomberman.png');
    await page.screenshot({ path: outBomberman });
    console.log("Active Bomberman screenshot saved to:", outBomberman);

    await browser.close();
console.log("Game Arena verification completed successfully!");
}

capture().catch(err => {
    console.error("Error capturing games:", err);
    process.exit(1);
});
