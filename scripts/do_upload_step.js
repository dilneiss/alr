const fs = require('fs');
const path = require('path');
const http = require('http');

const FILE_PATH = 'D:\\herd\\lojacelulares\\docs\\whatsapp-agent\\15-comissoes-vendedores-tecnicos\\comissao-sobre-faturamento-bruto-vs-comissao-sobre-lucro-liquido.md'; // i18n-exempt: external Zap Max UI or document fixture
const CLEAN_TITLE = 'Comissão sobre faturamento bruto vs comissão sobre lucro líquido no CELIT'; // i18n-exempt: external Zap Max UI or document fixture

async function getTargetId() {
  return new Promise((resolve, reject) => {
    http.get('http://127.0.0.1:9224/json', (res) => {
      let data = '';
      res.on('data', c => data += c);
      res.on('end', () => {
        try {
          const tabs = JSON.parse(data);
          const zap = tabs.find(t => t.url && t.url.includes('crm.zapmax.org/app/ai/knowledge/sources'));
          if (zap) {
            resolve(zap.id);
          } else {
            reject(new Error('Tab crm.zapmax.org/app/ai/knowledge/sources not found among open tabs!'));
          }
        } catch (e) {
          reject(e);
        }
      });
    }).on('error', reject);
  });
}

function runCdpAutomation(targetId) {
  return new Promise((resolve, reject) => {
    const ws = new WebSocket('ws://127.0.0.1:9224/cdp');
    let sessionId = null;
    let msgId = 1;

    const timeout = setTimeout(() => {
      ws.close();
      reject(new Error('15-second timeout while running CDP automation'));
    }, 15000);

    const send = (method, params = {}) => {
      const id = msgId++;
      const payload = { id, method, params };
      if (sessionId) payload.sessionId = sessionId;
      ws.send(JSON.stringify(payload));
      return id;
    };

    ws.onopen = () => {
      console.log('✓ Conectado ao CDP.');
      send('Target.attachToTarget', { targetId, flatten: true });
    };

    ws.onerror = (err) => {
      clearTimeout(timeout);
      reject(err);
    };

    ws.onmessage = async (event) => {
      try {
        const msg = JSON.parse(event.data);
        
        // 1. Target attached
        if (msg.id === 1 && msg.result) {
          sessionId = msg.result.sessionId;
console.log('✓ CDP session attached:', sessionId);

          // Bring the tab to the front
          send('Page.bringToFront');

          // Open the modal, click Document, and fill in the title
          const script = `
            (() => {
              // 1. If the modal is not open, click Add material
              const isModalOpen = () => Array.from(document.querySelectorAll('h1, h2, h3, [role="heading"], div'))
                .some(el => el.innerText && el.innerText.includes('Ensinar algo novo ao agente')); // i18n-exempt: external Zap Max UI or document fixture

              if (!isModalOpen()) {
                const addBtn = Array.from(document.querySelectorAll('button'))
                  .find(b => b.innerText && b.innerText.includes('Adicionar material')); // i18n-exempt: external Zap Max UI or document fixture
                if (addBtn) {
                  addBtn.click();
                }
              }

              // Helper to reliably click Document
              const selectDocumento = () => {
                // Finds a button labeled 'Document' with the description 'Text about your business'
                const docBtn = Array.from(document.querySelectorAll('button'))
                  .find(b => b.innerText && b.innerText.includes('Documento') && b.innerText.includes('Um texto do seu negócio')); // i18n-exempt: external Zap Max UI or document fixture
                
                if (docBtn) {
                  // Dispara eventos completos de clique
                  ['pointerdown', 'mousedown', 'pointerup', 'mouseup', 'click'].forEach(type => {
                    docBtn.dispatchEvent(new MouseEvent(type, { bubbles: true, cancelable: true, view: window }));
                  });
                  return { found: true, text: docBtn.innerText };
                }
                return { found: false };
              };

              // Helper to fill in the material name
              const fillNome = (title) => {
                const input = document.getElementById('material-nome') ||
                  document.querySelector('input[placeholder*="Política de troca"]'); // i18n-exempt: external Zap Max UI or document fixture
                if (input) {
                  input.focus();
                  const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value').set;
                  setter.call(input, title);
                  input.dispatchEvent(new Event('input', { bubbles: true }));
                  input.dispatchEvent(new Event('change', { bubbles: true }));
                  return { found: true, value: input.value };
                }
                return { found: false };
              };

              // Run the first attempt
              const docRes = selectDocumento();
              const nomeRes = fillNome(${JSON.stringify(CLEAN_TITLE)});

              return { docRes, nomeRes, modalOpen: isModalOpen() };
            })()
          `;

          send('Runtime.evaluate', { expression: script, returnByValue: true });
        }

        // 2. Initial evaluation result
        if (msg.id === 3 && msg.result) {
console.log('✓ First step (click Documento and enter a title):', msg.result.result.value); // i18n-exempt: external ZapMax UI label

          // Wait 600ms for rendering, then click Document again if needed
          setTimeout(() => {
            const recheckScript = `
              (() => {
                // Ensure Document is clicked again
                const docBtn = Array.from(document.querySelectorAll('button'))
                  .find(b => b.innerText && b.innerText.includes('Documento') && b.innerText.includes('Um texto do seu negócio')); // i18n-exempt: external Zap Max UI or document fixture
                if (docBtn) {
                  ['pointerdown', 'mousedown', 'pointerup', 'mouseup', 'click'].forEach(type => {
                    docBtn.dispatchEvent(new MouseEvent(type, { bubbles: true, cancelable: true, view: window }));
                  });
                }

                // Ensure the title is filled in
                const input = document.getElementById('material-nome') ||
                  document.querySelector('input[placeholder*="Política de troca"]'); // i18n-exempt: external Zap Max UI or document fixture
                if (input && input.value !== ${JSON.stringify(CLEAN_TITLE)}) {
                  input.focus();
                  const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value').set;
                  setter.call(input, ${JSON.stringify(CLEAN_TITLE)});
                  input.dispatchEvent(new Event('input', { bubbles: true }));
                  input.dispatchEvent(new Event('change', { bubbles: true }));
                }

                return {
                  docSelected: docBtn ? docBtn.className.includes('border-accent') : false,
                  nomeValue: input ? input.value : null
                };
              })()
            `;
            send('Runtime.evaluate', { expression: recheckScript, returnByValue: true });
          }, 600);
        }

        // 3. Recheck result -> Now attach the local file
        if (msg.id === 4 && msg.result) {
          console.log('✓ Confirmation of Document selection and name:', msg.result.result.value);

          console.log('• Getting the input[type=file] node to attach the file...');
          send('DOM.getDocument');
        }

        // 4. Recebeu DOM.getDocument
        if (msg.id === 5 && msg.result) {
          const rootNodeId = msg.result.root.nodeId;
          send('DOM.querySelector', {
            nodeId: rootNodeId,
selector: '#material-arquivo, input[type="file"]' // i18n-exempt: external DOM selector
          });
        }

        // 5. Recebeu nodeId do input
        if (msg.id === 6 && msg.result) {
          const nodeId = msg.result.nodeId;
          console.log('✓ File node found (nodeId:', nodeId + ')');
          console.log('• Enviando arquivo físico:', FILE_PATH); // i18n-exempt: external Zap Max UI or document fixture
          send('DOM.setFileInputFiles', {
            nodeId,
            files: [FILE_PATH]
          });
        }

        // 6. File attached successfully -> Check the final on-screen state
        if (msg.id === 7 && msg.result) {
          console.log('✓ File attached via CDP.');

          const verifyScript = `
            (() => {
const fileInput = document.getElementById('material-arquivo') || document.querySelector('input[type="file"]'); // i18n-exempt: external DOM selector
              const nomeInput = document.getElementById('material-nome') || document.querySelector('input[placeholder*="Política de troca"]'); // i18n-exempt: external Zap Max UI or document fixture
              const docBtn = Array.from(document.querySelectorAll('button'))
                .find(b => b.innerText && b.innerText.includes('Documento') && b.innerText.includes('Um texto do seu negócio')); // i18n-exempt: external Zap Max UI or document fixture
              const submitBtn = Array.from(document.querySelectorAll('button'))
                .find(b => b.innerText && b.innerText.includes('Adicionar ao acervo')); // i18n-exempt: external Zap Max UI or document fixture

              return {
                documentoSelected: docBtn ? docBtn.className.includes('border-accent') : false,
                nomePreenchido: nomeInput ? nomeInput.value : null,
                arquivoAnexado: fileInput && fileInput.files[0] ? fileInput.files[0].name : null,
                tamanhoArquivoBytes: fileInput && fileInput.files[0] ? fileInput.files[0].size : null,
                botaoAdicionarPronto: submitBtn ? !submitBtn.disabled : false
              };
            })()
          `;

          send('Runtime.evaluate', { expression: verifyScript, returnByValue: true });
        }

        // 7. Final verification result
        if (msg.id === 8 && msg.result) {
          const finalReport = msg.result.result.value;
          clearTimeout(timeout);
          ws.close();
          resolve(finalReport);
        }

      } catch (err) {
        clearTimeout(timeout);
        ws.close();
        reject(err);
      }
    };
  });
}

async function main() {
  console.log('========================================================================');
  console.log('  ALR DIRECT EXECUTION: UPLOAD THE FIRST DOCUMENT TO COMET            ');
  console.log('========================================================================');
  console.log(`Documento: ${FILE_PATH}`);
  console.log(`Título Limpo: ${CLEAN_TITLE}\n`); // i18n-exempt: external Zap Max UI or document fixture

  console.log('1. Localizando aba Zap Max no navegador Comet...');
  const targetId = await getTargetId();
  console.log(`✓ Aba identificada (ID: ${targetId})`);

  console.log('\n2. Running CDP automation (click Document, fill in the title, and attach the file)...');
  const result = await runCdpAutomation(targetId);

  console.log('\n========================================================================');
  console.log('✓ MODAL STATE REPORT IN THE COMET BROWSER:');
  console.log('========================================================================');
  console.log(JSON.stringify(result, null, 2));

  console.log('\n>>> Completed successfully! Check your Comet browser window. <<<');
}

main().catch(err => {
  console.error('\n❌ Error:', err.message);
  process.exit(1);
});
