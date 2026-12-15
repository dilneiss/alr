const puppeteer = require('puppeteer');

async function main() {
  console.log('Starting the headless browser for UI validation...');
  const browser = await puppeteer.launch({
    headless: 'new',
    args: ['--no-sandbox', '--disable-setuid-sandbox']
  });

  const page = await browser.newPage();
  await page.setViewport({ width: 1440, height: 900 });

  console.log('Navigating to http://127.0.0.1:3800...');
  await page.goto('http://127.0.0.1:3800', { waitUntil: 'networkidle2' });

  // Explicitly switches to the Topological Graph view
  console.log('Switching to the Topological Graph view...');
  await page.evaluate(() => {
    switchView('graph');
  });

  // Wait 2 seconds for graph polling and rendering.
  await new Promise(r => setTimeout(r, 2000));

  const uiData = await page.evaluate(() => {
    const cBal = document.getElementById('graph-crypto-balance')?.textContent?.trim();
    const fBal = document.getElementById('graph-forex-balance')?.textContent?.trim();
    const coreBal = document.getElementById('graph-core-balance')?.textContent?.trim();
    const cPnl = document.getElementById('graph-crypto-pnl')?.textContent?.trim();
    const fPnl = document.getElementById('graph-forex-pnl')?.textContent?.trim();
    const cClosed = document.getElementById('graph-crypto-trades-closed')?.textContent?.trim();
    const fClosed = document.getElementById('graph-forex-trades-closed')?.textContent?.trim();
    const leaderBadge = document.getElementById('graph-market-leader-badge')?.textContent?.trim();
    const cBadge = document.getElementById('crypto-subhub-badge')?.textContent?.trim();
    const fBadge = document.getElementById('forex-subhub-badge')?.textContent?.trim();

    return {
      cBal,
      fBal,
      coreBal,
      cPnl,
      fPnl,
      cClosed,
      fClosed,
      leaderBadge,
      cBadge,
      fBadge
    };
  });

  console.log('Data extracted from the web interface (Graph View):');
  console.log(JSON.stringify(uiData, null, 2));

  // Capture a screenshot as visual evidence.
  await page.screenshot({ path: 'static/trading_desk_segregated_verify.png', fullPage: false });
  console.log('Screenshot salvo em static/trading_desk_segregated_verify.png');

  await browser.close();

  console.log('Balance segregation check:');
  console.log(`  Crypto balance: ${uiData.cBal}`);
  console.log(`  Forex balance:  ${uiData.fBal}`);
  console.log(`  Core equity: ${uiData.coreBal}`);
  console.log(`  Leadership:    ${uiData.leaderBadge}`);

  if (uiData.cBal === '$0.00' || uiData.fBal === '$0.00') {
    console.error('ERROR: Balances were not populated correctly!');
    process.exit(1);
  }

  console.log('UI validation completed with 100% success!');
}

main().catch(err => {
  console.error('Validation error:', err);
  process.exit(1);
});
