# Jev Kit · 100 apps

The 100 **Jev** apps, ready to run on **your** server, with **your** login and adapted to **your** business. Jev is the TypeSafe decision model: it receives data and questions and returns probabilities in ~0.3 s, for ~US$0.0001 per decision. They are support desks that organize themselves, sales that read intent, moderation, live voice, games, data and much more. The complete list is in `catalogo/CATALOG.md`.

Your **AI agent** (Claude Code, Codex or Gemini CLI) is the one who installs it. It reads the `AGENTS.md` in this folder and walks through the setup with you, step by step.

## What you need
1. **A Hostinger VPS.** It is mandatory: the kit checks the Hostinger API and does not work without it.
   Don't have one? Get it here: **https://www.hostinger.com/vps-hosting**. The **KVM 2** (8 GB) runs the light apps comfortably. Choose **Ubuntu 24.04**.
2. **An OpenRouter account** with a few dollars of credit (https://openrouter.ai). US$5 buys tens of thousands of decisions.
3. **Node.js 22** (https://nodejs.org) and an agent: **Claude Code** (https://claude.com/claude-code) is the recommended one.
4. **Optional:** your own domain. Without it, the apps stay on the VPS free address, with HTTPS.

## How to start
- **Mac:** double-click `COMECE-AQUI.command`. If macOS blocks it, right-click → Open.
- **Windows:** double-click `COMECE-AQUI.bat`.
- **Linux, or from the terminal:** enter the folder and run `bash comece-aqui.sh`, or open your agent here (`claude`) and say
  "hi". The setup starts immediately.

In Claude Code, accept the "trust this folder?" prompt: that is what unlocks the kit commands. Then the agent will:
1. check your Hostinger VPS (the **gate**);
2. ask what you want to solve and suggest the right apps (or install all 100);
3. ask for the OpenRouter key and the address (your own domain or the free VPS one);
4. prepare the VPS (Docker, automatic HTTPS, single sign-on) without deleting anything already on it;
5. deploy, test each app the way a person would use it and hand over the links and the login.

It takes 15 to 30 minutes, almost all of it waiting for the VPS. You can stop and continue later: the kit remembers where it stopped.

## After installing
- **Adapt an app:** "adapt app 21 to my clinic". The agent edits the app file, tests it and deploys it.
- **Use it on a site or in another project:** link, iframe or the exported code. See `docs/INTEGRAR.md`.
- **Create a new app:** `docs/CREATING-AN-APP.md`.
- **Check the spend and what is live:** "how is the installation?" (`node kit/jev-kit.mjs status`).

## What is in this folder
| Folder | What |
|---|---|
| `AGENTS.md`, `CLAUDE.md`, `GEMINI.md` | the installer agent instructions |
| `kit/` | the installer (`node kit/jev-kit.mjs ajuda`) |
| `apps/` | the 100 apps: 17 large ones (`apps/<id>/`) and 83 models (`apps/modelos/public/<id>/app.config.mjs`) |
| `plataforma/` | the shared base: the Jev gateway (the only place holding your key), single sign-on and shared screens |
| `catalogo/` | the list of the 100 apps (`CATALOG.md`) |
| `docs/` | Hostinger, integration, app creation and common problems |
| `segredos/` | where your tokens and keys live, only on your computer |

## Security
- Your tokens and keys live only in `segredos/`, on your computer, and on the VPS in files only root can read. The
  OpenRouter key never reaches the browser.
- The Hostinger token is valid for the whole account. The kit only **reads** the account, and the few writes (SSH key,
  snapshot, DNS, firewall) always ask for your "yes" first. Create the token with a short expiry and delete it in hPanel
  when you are done.
- Every app sits behind your login, and Jev spending has a daily cap.

Kit JEV is available under the [MIT License](../../LICENSE). Third-party assets and services retain their own terms.
