# segredos/

Here the kit keeps, on this computer only, what belongs to you and must not leak:
- `hostinger-token.txt`: the Hostinger API token (valid for the whole account; create it with a short expiry);
- `openrouter-key.txt`: the OpenRouter key (create it with a credit limit);
- `elevenlabs-key.txt` and `youtube-key.txt`: optional;
- `ssh/`: the kit's SSH key to enter your VPS;
- `apps-login-password.txt` and `sessions-secret.txt`: the app login password and the session secret.

Do not share this folder, do not email it, and do not commit it to Git (`.gitignore` already ignores it). If any value leaks,
generate another one in the origin panel (hPanel → API, openrouter.ai/keys) and run `node kit/jev-kit.mjs publish` again.
