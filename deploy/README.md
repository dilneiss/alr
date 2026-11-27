# Teacher Adapter (local-first) — operação e rollback

## O que é

`alr teacher-adapter` expõe `POST /api/decide-jev` **somente em loopback**. Toda
decisão tenta primeiro o motor System 1 local (`JevTypedJudgeEngine`). O
provedor LLM configurado em `LLM_BASE_URL`, `LLM_API_KEY` e `LLM_MODEL` só é
chamado quando:

- alguma resposta local fica abaixo de `ALR_TEACHER_THRESHOLD` (padrão `0.70`);
- o motor local falha;
- a resposta local não é utilizável.

O endpoint canônico `/v1/systemone` **não foi alterado** e continua 100% local.
O adaptador é usado pelo caminho de professor já existente do ALR
(`ALR_TEACHER_URL` → `/api/v1/decisions`, `/api/decision` e
`/v1/chat/completions`).

## Arquivos e variáveis

- Binário: `target/release/alr.exe` (Windows) ou `target/release/alr`.
- Token do adaptador: `data/teacher-adapter.token` (modo `0600` em Unix).
- Configuração: `.env` na raiz do projeto, carregado pelo processo.
- Variáveis:
  - `ALR_TEACHER_TOKEN_FILE` — caminho do token (padrão `data/teacher-adapter.token`).
  - `ALR_TEACHER_ADAPTER_TOKEN` — token inline (tem precedência).
  - `ALR_TEACHER_THRESHOLD` — limiar local (padrão `0.70`).
  - `LLM_BASE_URL`, `LLM_API_KEY`, `LLM_MODEL` — professor de fallback.
  - `ALR_TEACHER_URL`, `ALR_TEACHER_KEY` — como o ALR encontra o adaptador.

Nunca versione `.env` nem o token. Ambos já estão fora do Git (`.env` e `data/`
são ignorados, exceto o catálogo do Kit).

> **Estado deste host:** nenhuma credencial `LLM_*` estava configurada no
> ambiente ou no `.env`. O adaptador sobe com `llm_configured: false` e opera
> somente com o motor local. Para habilitar o fallback real, preencha
> `LLM_BASE_URL`, `LLM_API_KEY` e `LLM_MODEL` e reinicie o adaptador.

## Subir manualmente

```bash
# 1. Compilar
cargo build --release -p alr-cli --bin alr

# 2. Subir o adaptador (loopback 127.0.0.1:5273)
./target/release/alr teacher-adapter --port 5273

# 3. Subir o ALR Playground/API
./target/release/alr playground --port 3000
```

No Windows, os atalhos são `deploy\run-teacher-adapter.cmd` e
`deploy\run-playground.cmd`.

## Autostart

### Windows (ambiente atual)

`schtasks /Create` foi negado neste host (exige privilégio administrativo).
O autostart foi configurado sem admin pela pasta **Startup** do usuário:

```text
%APPDATA%\Microsoft\Windows\Start Menu\Programs\Startup\ALR Teacher Adapter.cmd
%APPDATA%\Microsoft\Windows\Start Menu\Programs\Startup\ALR Playground.cmd
```

Cada atalho faz `cd` para a raiz do projeto e inicia o binário release com
`start`, então o logon não bloqueia na janela do processo. Teste sem relogar:

```bat
cmd /c call "%APPDATA%\Microsoft\Windows\Start Menu\Programs\Startup\ALR Teacher Adapter.cmd"
cmd /c call "%APPDATA%\Microsoft\Windows\Start Menu\Programs\Startup\ALR Playground.cmd"
```

Alternativa com privilégio administrativo (não aplicada aqui): criar as
tarefas `ALR_TeacherAdapter` e `ALR_Playground` com `schtasks /SC ONLOGON`.

### Linux (systemd de usuário)

O ambiente onde esta implementação foi validada é Windows e não possui
systemd. Em um host Linux, a unit equivalente é:

```ini
# ~/.config/systemd/user/alr-teacher-adapter.service
[Unit]
Description=ALR Teacher Adapter (local-first)
After=network.target

[Service]
Type=simple
WorkingDirectory=/caminho/para/alr
ExecStart=/caminho/para/alr/target/release/alr teacher-adapter --port 5273
Restart=on-failure
RestartSec=5

[Install]
WantedBy=default.target
```

```bash
systemctl --user daemon-reload
systemctl --user enable --now alr-teacher-adapter.service
```

O adaptador escuta apenas `127.0.0.1`; não abra a porta no firewall nem a
publique atrás do proxy reverso.

## Atualização automática

Não existe rotina de auto-update configurada neste ambiente. Se ela for criada,
o adaptador é código versionado (`crates/alr-cli/src/teacher_adapter.rs`), então
sobrevive a `git pull` + rebuild. Reaplique apenas `.env` e o token caso o
diretório `data/` seja recriado.

## Rollback

1. Remover o autostart (Windows):

   ```bash
   rm -f "$APPDATA/Microsoft/Windows/Start Menu/Programs/Startup/ALR Teacher Adapter.cmd"
   rm -f "$APPDATA/Microsoft/Windows/Start Menu/Programs/Startup/ALR Playground.cmd"
   ```

   Se as tarefas agendadas chegaram a ser criadas em outro host:

   ```bat
   schtasks /Delete /TN "ALR_TeacherAdapter" /F
   schtasks /Delete /TN "ALR_Playground" /F
   ```

2. Parar os processos em execução:

   ```bash
   # Windows
   taskkill //F //IM alr.exe
   # Linux
   systemctl --user disable --now alr-teacher-adapter.service
   ```

3. Remover do `.env` apenas as linhas acrescentadas:

   ```text
   ALR_TEACHER_URL=...
   ALR_TEACHER_KEY=...
   ALR_TEACHER_LOG=...
   ```

4. Remover o token e os artefatos locais:

   ```bash
   rm -f data/teacher-adapter.token data/alr-teacher.log data/test-cookies.txt
   ```

5. Reverter o código, se desejado:

   ```bash
   git checkout -- crates/alr-cli/src/lib.rs crates/alr-cli/src/main.rs
   rm -f crates/alr-cli/src/teacher_adapter.rs
   rm -rf deploy
   cargo build --release -p alr-cli --bin alr
   ```

O `/v1/systemone` e a autenticação do Playground não dependem do adaptador;
removê-lo não altera esses endpoints.
