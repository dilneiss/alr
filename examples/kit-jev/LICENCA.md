# Kit Jev · 100 apps terms of use

The kit is made and distributed by **Maestros da IA**. By using the kit or any part of it, you accept these terms.

## 1. What you may do
- Use the apps in your own business or in your clients' businesses, with or without commercial purpose.
- Read, study, adapt and modify the code and the apps freely.
- Export apps into your projects (`node kit/jev-kit.mjs exportar`) and integrate them into your own sites and systems.

## 2. The condition: a Hostinger VPS
- The kit and the apps may only be used by someone with an active **Hostinger VPS**, verified by the kit gate against the official
  Hostinger API. The apps run on that VPS, or on a computer belonging to the same person holding the gate stamp.
- It is not permitted to remove, disable or circumvent the gate (`kit/lib/portao.mjs`, the `portao.json` stamps and the
  gateway and app-server checks), nor to distribute versions that do so.
- The Hostinger link in this kit (https://www.hostg.xyz/SHK4Y) is a Maestros da IA partner link. The coupon
  MAESTROS10 gives you a discount.

## 3. What you may not do
- Resell, sublicense or redistribute the kit, in whole or in part, as a product, model pack or course.
  Distributing the apps you built for your business or for a client, within these rules, is allowed.
- Use **Jev** or its answers to train, fine-tune or distill another model, nor to create a competing product. This rule comes from
  the TypeSafe terms, Jev's owner, and also applies through OpenRouter.
- Use the apps to deceive people, collect data without a legal basis or break laws (including the LGPD).

## 4. No warranty
The kit is provided "as is", with no warranty of operation, of third-party availability (Hostinger, OpenRouter,
TypeSafe) or of fitness for a specific purpose. VPS, OpenRouter, domain and optional service costs are yours. The
data your apps process is your responsibility. Set spending caps (`node kit/jev-kit.mjs orcamento`)
and review each app before using it with real clients.

## 5. Third-party components
- **Fonts:** SIL Open Font License 1.1 or Apache 2.0, with each family's license in `LICENCAS.txt` (or `OFL.txt`)
  inside each app's `fonts` folder and in `apps/modelos/public/_motor/fontes/`.
- **MediaPipe** (the face reader of the app Vitrine que Lê o Seu Rosto): Apache 2.0, loaded by the browser.
- **Docker images** used on the VPS: Caddy (Apache 2.0), Node.js (MIT) and Playwright (Apache 2.0, only in the QA
  Adversarial app).
- **Services:** Jev (TypeSafe), through OpenRouter, and the text model through OpenRouter (default: Gemini 2.5 Flash-Lite). Each one's terms apply.
