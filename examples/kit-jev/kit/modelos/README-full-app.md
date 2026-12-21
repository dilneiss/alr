# {{TITLE}}

{{SUMMARY}}

This folder was exported by **Kit Jev**: it is app `{{ID}}` with everything it needs to run outside the kit.

## How to run
1. Install **Node.js 22** or newer (https://nodejs.org).
2. Copy `.env.example` to `.env` and paste your OpenRouter key (`OPENROUTER_API_KEY=sk-or-...`).
3. In this folder, run `node start.mjs` and open http://localhost:3000.

`start.mjs` starts two things:
- the **gateway** (`gateway/server.mjs`): the only place with your key. It also controls the budget and the per-IP limit;
- the **app** (`apps/{{ID}}/server.mjs`), which asks the gateway for decisions.

## To use it in your project
- **Link or iframe:** publish the app through the kit on your Hostinger VPS and mark it as public
  (`node kit/jev-kit.mjs apps public {{ID}}`). Then point your website's link or `<iframe>` to its address.
- **Code:** each decision's logic lives in `apps/{{ID}}/server.mjs`, which builds the `state` and the questions and calls
  Jev through the gateway. The screen lives in `apps/{{ID}}/public/`. Copy the route you want to your server and keep the
  key always on the server.
- **Production:** this app runs on your Hostinger VPS, behind the kit login, with `node kit/jev-kit.mjs publish`.

## Rules that apply here too
- `gate.json` is the kit stamp: without it, the gateway makes no decisions.
- The OpenRouter key stays only in `.env` and in the gateway. Never put it in the browser or in Git.
- TypeSafe terms (owner of Jev): using Jev responses to train or distill another model is forbidden.
