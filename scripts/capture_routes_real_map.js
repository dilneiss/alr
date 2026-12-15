const puppeteer = require('puppeteer');
const path = require('path');

async function capture() {
    console.log("Starting Puppeteer to capture screenshot do Otimizador de Rotas em Mapa Real...");
    const browser = await puppeteer.launch({
        headless: 'new',
        args: ['--no-sandbox', '--disable-setuid-sandbox']
    });

    const page = await browser.newPage();
    await page.setViewport({ width: 1568, height: 945 });

    console.log("Navigating to the Playground...");
    await page.goto('http://localhost:3000', { waitUntil: 'networkidle2', timeout: 30000 });

    console.log("Clicando na aba de Otimizador de Rotas...");
    await page.click('.mode-btn[data-view="routes"]');

    // Wait for Leaflet to load the map tiles and mount the container.
    console.log("Waiting for the Leaflet map to render and the initial route calculation to finish...");
    await page.waitForSelector('#routes-real-map', { timeout: 10000 });
    await new Promise(r => setTimeout(r, 2500));

    // Capture the initial route in São Paulo. // i18n-exempt: Brazilian city proper name
    const outputPath1 = path.join(__dirname, '..', 'static', 'playground-routes-hero.png');
    await page.screenshot({ path: outputPath1 });
    console.log("Screenshot inicial salvo em:", outputPath1);

    // Now simulate changing the ZIP code to Rio de Janeiro (20040-002).
    console.log("Testing ZIP-code search: 20040-002 (Av. Rio Branco, Rio de Janeiro)..."); // i18n-exempt: Brazilian address fixture
    await page.evaluate(() => {
        const input = document.getElementById('routes-input-cep');
        if (input) {
            input.value = '20040-002';
        }
        const btn = document.getElementById('btn-routes-search-cep');
        if (btn) btn.click();
    });

    await new Promise(r => setTimeout(r, 2500));

    const outputPath2 = path.join(__dirname, '..', 'static', 'playground-routes-repositioned.png');
    await page.screenshot({ path: outputPath2 });
    console.log("Screenshot reposicionado em 20040-002 salvo em:", outputPath2);

    await browser.close();
    console.log("Captures completed successfully!");
}

capture().catch(err => {
    console.error("Error ao capturar screenshot:", err);
    process.exit(1);
});
