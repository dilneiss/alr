# Using the apps in your project

The apps are born on your VPS, behind your login (`https://jev.<domain>`). There are three ways to take one of them to your
site, system, or repository.

## 1. Link or iframe (no coding)
1. Make the app public, without login: `node kit/jev-kit.mjs apps public <id>`, then `node kit/jev-kit.mjs publish`.
2. Use its address:
   - full app: `https://jev-<id>.<domain>/`;
   - model: `https://jev.<domain>/m/<id>/`.
3. On your site:
   ```html
   <iframe src="https://jev.YOUR-DOMAIN/m/recepcionista-whatsapp/" style="width:100%;height:760px;border:0" allow="microphone; camera"></iframe>
   ```
   The `allow="microphone; camera"` is only needed for voice and camera apps.

A public app spends OpenRouter credit for any visitor. The gateway has a per-IP limit and a daily cap
(`node kit/jev-kit.mjs budget`). To require login again: `apps private <id>` and `publish`.

## 2. Export the code (to another server or to study)
```bash
node kit/jev-kit.mjs export <id> --destination ../my-project/jev-<id>
```
- **Model:** the folder contains `server.mjs` (Node 22, no dependencies), `public/` (the screen), and `app.config.mjs`.
  Copy `.env.example` to `.env` with your key and run `node server.mjs`.
- **Full app:** the folder contains the app, the base (`shared/`), and the gateway, with a `start.mjs` that starts both.
- The folder includes `gate.json` (the stamp of your Hostinger VPS): without it, the server does not start. The exported app runs on
  your VPS or on your computer. To put it live, the simplest path is still the kit itself.

## 3. Calling the app through the API (from your backend)
Each model answers at `POST /m/<id>/api/decide`. Full apps have their routes in `apps/<id>/server.mjs`.
- With the app **public**, call it directly from your server:
  ```bash
  curl -s https://jev.YOUR-DOMAIN/m/inbox-organiza/api/decide -H 'Content-Type: application/json' \
    -d '{"itens":[{"chave":"e1","texto":"Subject: Late order. My order 4521 has not arrived, can you check?"},
                  {"chave":"e2","texto":"Subject: Partnership. We are an agency and want to resell your products."}]}'
  ```
  Response (measured): `e1` → `tipo: cliente`, `e2` → `tipo: venda`, in ~0.12 s, for ~US$ 0.00005 per call.
  In queue models (engine `fluxo`), each item carries `chave` + `texto`. Other engines (conversation, live, agent…)
  receive another format: open the app with the browser developer tools (**Network** tab), press
  **▶ See it working**, and copy the body of `POST …/api/decide`. The **🔍 What Jev sees** panel shows what the server
  sent to Jev from it.
- What comes back: Jev's answers for each item (chosen option, probabilities, and confidence), latency, and cost.
- To change the decision rule, edit `app.config.mjs` (models) or `server.mjs` (full apps) and publish.

## Best practices
- The OpenRouter key stays on the server (gateway or `.env`), never in the browser or in Git.
- Set the confidence threshold: above it the system acts on its own; below it a person decides.
- Test with labeled examples before automating (`node kit/jev-kit.mjs test <id>`).
- TypeSafe terms: do not use Jev responses to train another model.
