// Registers the 100 Kit JEV apps as regular Playground items in existing
// sections. Clicking any item opens the app in a full-viewport modal with two
// tabs: App (embedded Node app) and Test on ALR (examples, editable state,
// answer-key checks, gateway probe and the aggregate model test).
(() => {
  const state = {
    apps: [],
    loaded: false,
    loading: false,
    activeApp: null,
    activeId: null,
    activeTab: "app",
    listenersBound: false,
    registered: false,
    itemsById: new Map(),
    details: new Map(),
    caseResults: new Map(),
    caseIndex: 0,
    detail: null,
    testAll: null,
    testAllStatus: "",
    testAllError: false,
    workResults: new Map(),
    testAllWorks: null,
    testAllWorksStatus: "",
    testAllWorksError: false,
    session: 0,
    workRunningId: null,
    workStartedFor: null,
    workUrl: null,
    workStatusText: "",
    workStatusError: false,
  };

  const CATEGORY_LABELS = {
    "ao-vivo": "Live",
    imediata: "Instant",
    atendimento: "Support",
    confianca: "Trust",
    vendas: "Sales",
    dados: "Data",
    construtores: "Builders",
    voz: "Voice",
    educacao: "Education",
    radares: "Radar",
    juridico: "Legal",
    "casa-jogos": "Home & Games",
  };

  // Existing Playground sections that host each Kit JEV category.
  const SECTION_BY_CATEGORY = {
    construtores: "decisions",
    "casa-jogos": "games",
    dados: "database",
    voz: "automation",
    atendimento: "automation",
    imediata: "automation",
    juridico: "automation",
    confianca: "qa",
    vendas: "agent_ops",
    radares: "agent_ops",
    "ao-vivo": "agent_ops",
    educacao: "tutorials",
  };

  function el(tag, className, text) {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text != null) node.textContent = text;
    return node;
  }

  function categoryLabel(slug) {
    if (CATEGORY_LABELS[slug]) return CATEGORY_LABELS[slug];
    if (!slug) return "Kit JEV";
    return String(slug)
      .replace(/[-_]+/g, " ")
      .replace(/\b\w/g, (letter) => letter.toUpperCase());
  }

  function sectionFor(app) {
    return (
      SECTION_BY_CATEGORY[app.categoria] ||
      (app.modelo ? "decisions" : "automation")
    );
  }

  function paintHeaderStatus() {
    const status = document.getElementById("kjev-work-status");
    if (!status) return;
    if (state.activeTab === "test") {
      status.className = "kjev-work-status";
      const app = state.activeApp;
      if (!app) {
        status.textContent = "";
      } else if (app.modelo) {
        status.textContent = "Local ALR engine · $0.00 · no external teacher";
      } else {
        status.textContent = "Interactive work · ALR gateway check on demand";
      }
      return;
    }
    status.className = `kjev-work-status${state.workStatusError ? " erro" : ""}`;
    status.textContent = state.workStatusText;
  }

  function setHeaderStatus(text, isError = false) {
    state.workStatusText = text;
    state.workStatusError = Boolean(isError);
    paintHeaderStatus();
  }

  function updateUrlState() {
    const url = new URL(window.location.href);
    if (state.activeId) {
      url.searchParams.set("kit", state.activeId);
      url.searchParams.delete("app");
      if (state.activeTab === "test") url.searchParams.set("tab", "test");
      else url.searchParams.delete("tab");
    } else {
      url.searchParams.delete("kit");
      url.searchParams.delete("app");
      url.searchParams.delete("tab");
    }
    try {
      window.history.replaceState(null, "", url);
    } catch (_) {}
  }

  function bindControls() {
    if (state.listenersBound) return;
    state.listenersBound = true;

    document.querySelectorAll(".kjev-work-tab").forEach((button) => {
      button.addEventListener("click", () => setTab(button.dataset.kjevTab));
    });
    const modal = document.getElementById("kjev-work-modal");
    const closeBtn = document.getElementById("kjev-work-close");
    const stopBtn = document.getElementById("kjev-work-stop");
    const reloadBtn = document.getElementById("kjev-work-reload");
    if (closeBtn) closeBtn.addEventListener("click", closeKjevWork);
    if (stopBtn) stopBtn.addEventListener("click", () => stopActiveWork());
    if (reloadBtn) reloadBtn.addEventListener("click", reloadActiveWork);
    if (modal) {
      modal.addEventListener("click", (event) => {
        if (event.target === modal) closeKjevWork();
      });
    }
    document.addEventListener("keydown", (event) => {
      if (event.key !== "Escape" && event.key !== "Esc") return;
      const workModal = document.getElementById("kjev-work-modal");
      if (workModal && !workModal.hidden) closeKjevWork();
    });
  }

  function registerCatalog(apps) {
    const menu = window.ALR_MENU_CATEGORIES;
    if (!menu || state.registered) return;
    state.registered = true;

    for (const app of apps) {
      const sectionKey = sectionFor(app);
      const section = menu[sectionKey];
      if (!section || !Array.isArray(section.items)) continue;
      const label = categoryLabel(app.categoria);
      const sub = app.resumo ? `${label} — ${app.resumo}` : label;
      const item = {
        id: `kit_${app.id}`,
        view: `kit_${app.id}`,
        title: app.titulo || app.id,
        sub,
        icon: app.emoji || "🧩",
        badge: app.modelo ? "Model" : "App",
        kitApp: app,
      };
      section.items.push(item);
      state.itemsById.set(app.id, { item, sectionKey });
    }
    if (typeof window.refreshPlaygroundSubmenu === "function") {
      window.refreshPlaygroundSubmenu();
    }
  }

  function resetWork() {
    const id = state.workRunningId;
    state.workRunningId = null;
    state.workStartedFor = null;
    state.workUrl = null;
    const frame = document.getElementById("kjev-work-frame");
    if (frame) frame.src = "about:blank";
    if (id) {
      fetch(`/api/v1/kit/work/${encodeURIComponent(id)}/stop`, {
        method: "POST",
      }).catch(() => {});
    }
  }

  function stopActiveWork() {
    state.session += 1;
    resetWork();
    if (state.activeTab === "app") {
      setHeaderStatus(
        "Stopped. Reload the app or choose another Playground item.",
      );
    }
  }

  async function reloadActiveWork() {
    const app = state.activeApp;
    if (!app) return;
    state.session += 1;
    resetWork();
    if (state.activeTab === "app") startWorkFor(app);
  }

  async function closeKjevWork() {
    state.session += 1;
    resetWork();
    const modal = document.getElementById("kjev-work-modal");
    if (modal) modal.hidden = true;
    document.body.style.overflow = "";
    state.activeApp = null;
    state.activeId = null;
    state.activeTab = "app";
    state.detail = null;
    state.caseIndex = 0;
    const pane = document.getElementById("kjev-pane-test");
    if (pane) pane.innerHTML = "";
    paintHeaderStatus();
    updateUrlState();
  }

  function ensureWorkRunning(app) {
    if (!app) return;
    if (state.workStartedFor === app.id) {
      const frame = document.getElementById("kjev-work-frame");
      if (frame && (frame.src === "about:blank" || !frame.src) && state.workUrl) {
        frame.src = state.workUrl;
      }
      return;
    }
    startWorkFor(app);
  }

  async function startWorkFor(app) {
    const frame = document.getElementById("kjev-work-frame");
    if (!frame || !app) return;
    const session = state.session;
    state.workStartedFor = app.id;
    setHeaderStatus("Starting the Node app inside the Playground…");
    frame.src = "about:blank";
    try {
      const response = await fetch(
        `/api/v1/kit/work/${encodeURIComponent(app.id)}/start`,
        { method: "POST" },
      );
      const data = await response.json();
      if (!response.ok || !data.ok) {
        throw new Error(data.error || `HTTP ${response.status}`);
      }
      if (state.session !== session || state.activeId !== app.id) {
        await fetch(`/api/v1/kit/work/${encodeURIComponent(app.id)}/stop`, {
          method: "POST",
        }).catch(() => {});
        return;
      }
      state.workRunningId = app.id;
      state.workUrl = data.proxy_url || data.url;
      frame.src = state.workUrl;
      setHeaderStatus(
        `Running inside the Playground · ${data.provider || "ALR local"} · $0.00`,
      );
    } catch (err) {
      if (state.session !== session || state.activeId !== app.id) return;
      state.workStartedFor = null;
      state.workRunningId = null;
      state.workUrl = null;
      setHeaderStatus(
        "Could not start this app: " +
          (err && err.message ? err.message : String(err)),
        true,
      );
    }
  }

  function setTab(tab) {
    const app = state.activeApp;
    if (!app) return;
    const effective = tab === "test" ? "test" : "app";
    state.activeTab = effective;
    document.querySelectorAll(".kjev-work-tab").forEach((button) => {
      const active = button.dataset.kjevTab === effective;
      button.classList.toggle("active", active);
      button.setAttribute("aria-selected", active ? "true" : "false");
    });
    const appPane = document.getElementById("kjev-pane-app");
    const testPane = document.getElementById("kjev-pane-test");
    if (appPane) appPane.hidden = effective !== "app";
    if (testPane) testPane.hidden = effective !== "test";
    const reloadBtn = document.getElementById("kjev-work-reload");
    const stopBtn = document.getElementById("kjev-work-stop");
    if (reloadBtn) reloadBtn.hidden = effective !== "app";
    if (stopBtn) stopBtn.hidden = effective !== "app";
    paintHeaderStatus();
    updateUrlState();
    if (effective === "app") {
      ensureWorkRunning(app);
    } else {
      renderTestPane(app);
    }
  }

  async function openKjevWork(app, options = {}) {
    if (!app) return;
    const modal = document.getElementById("kjev-work-modal");
    const title = document.getElementById("kjev-work-title");
    const meta = document.getElementById("kjev-work-meta");
    const frame = document.getElementById("kjev-work-frame");
    if (!modal || !frame) return;

    state.session += 1;
    resetWork();
    state.activeApp = app;
    state.activeId = app.id;
    state.detail = null;
    state.caseIndex = 0;
    state.workStatusText = "";
    state.workStatusError = false;

    modal.hidden = false;
    document.body.style.overflow = "hidden";
    if (title) title.textContent = `${app.emoji || "🧩"} ${app.titulo || app.id}`;
    if (meta) {
      const bits = [app.modelo ? "Decision model" : "Interactive work"];
      if (app.motor) bits.push(app.motor);
      bits.push(categoryLabel(app.categoria));
      bits.push(app.id);
      meta.textContent = bits.join(" · ");
    }
    const pane = document.getElementById("kjev-pane-test");
    if (pane) pane.innerHTML = "";

    setTab(options.tab === "test" ? "test" : "app");
  }

  function openKjevWorkById(appId, tab) {
    const entry = state.itemsById.get(appId);
    if (!entry) return;
    window.__activeKitItemId = entry.item.id;
    if (typeof window.selectCategory === "function") {
      window.selectCategory(entry.sectionKey, false);
    }
    if (typeof window.refreshPlaygroundSubmenu === "function") {
      window.refreshPlaygroundSubmenu();
    }
    openKjevWork(entry.item.kitApp, { tab: tab === "test" ? "test" : "app" });
  }

  async function loadDetail(id) {
    if (state.details.has(id)) return state.details.get(id);
    const response = await fetch(`/api/v1/kit/app/${encodeURIComponent(id)}`, {
      cache: "no-store",
    });
    const data = await response.json();
    if (!response.ok) throw new Error(data.error || `HTTP ${response.status}`);
    state.details.set(id, data);
    return data;
  }

  function renderTestPane(app) {
    const pane = document.getElementById("kjev-pane-test");
    if (!pane) return;
    pane.innerHTML = "";
    const shell = el("div", "kjev-test-shell");

    const toolbar = el("div", "kjev-test-toolbar");
    const tags = el("div", "kjev-test-tags");
    if (app.modelo) {
      tags.appendChild(el("span", "kjev-tag", app.motor || "decision model"));
      tags.appendChild(
        el(
          "span",
          "kjev-tag",
          app.decisoes > 0 ? `${app.decisoes} decisions` : "dynamic decisions",
        ),
      );
      if (app.casos > 0) {
        tags.appendChild(
          el("span", "kjev-tag", `${app.casos} example batches`),
        );
      }
      if (app.com_gabarito) {
        tags.appendChild(el("span", "kjev-tag key", "answer key"));
      }
      if (!app.executavel) {
        tags.appendChild(el("span", "kjev-tag muted", "no runnable example"));
      }
    } else {
      tags.appendChild(el("span", "kjev-tag muted", "interactive work"));
      tags.appendChild(el("span", "kjev-tag", "ALR gateway: /v1/decide"));
    }
    if (app.origem) {
      tags.appendChild(el("span", "kjev-tag muted", `source: ${app.origem}`));
    }
    toolbar.appendChild(tags);

    const actions = el("div", "kjev-test-actions-row");
    const modelCount = state.apps.filter((item) => item.modelo).length;
    const workCount = state.apps.filter((item) => !item.modelo).length;
    const testAllBtn = el("button", "kjev-run-btn", `Test all ${modelCount} models`);
    testAllBtn.type = "button";
    testAllBtn.id = "kjev-test-all-run";
    testAllBtn.addEventListener("click", () => runTestAll(testAllBtn, testAllStatus));
    actions.appendChild(testAllBtn);
    const testAllWorksBtn = el(
      "button",
      "kjev-run-btn secondary",
      `Test all ${workCount} works`,
    );
    testAllWorksBtn.type = "button";
    testAllWorksBtn.id = "kjev-test-all-works-run";
    testAllWorksBtn.addEventListener("click", () =>
      runTestAllWorks(testAllWorksBtn, testAllWorksStatus),
    );
    actions.appendChild(testAllWorksBtn);
    const testAllStatus = el("span", "kjev-run-status", state.testAllStatus || "");
    testAllStatus.id = "kjev-test-all-status";
    if (state.testAllError) testAllStatus.classList.add("erro");
    actions.appendChild(testAllStatus);
    const testAllWorksStatus = el(
      "span",
      "kjev-run-status",
      state.testAllWorksStatus || "",
    );
    testAllWorksStatus.id = "kjev-test-all-works-status";
    if (state.testAllWorksError) testAllWorksStatus.classList.add("erro");
    actions.appendChild(testAllWorksStatus);
    toolbar.appendChild(actions);
    shell.appendChild(toolbar);

    const appHost = el("div", "kjev-test-app");
    appHost.id = "kjev-test-app";
    shell.appendChild(appHost);

    const allResults = el("div", "kjev-test-all-results");
    allResults.id = "kjev-test-all-results";
    allResults.hidden = true;
    shell.appendChild(allResults);

    const allWorksResults = el("div", "kjev-test-all-results");
    allWorksResults.id = "kjev-test-all-works-results";
    allWorksResults.hidden = true;
    shell.appendChild(allWorksResults);
    pane.appendChild(shell);
    pane.scrollTop = 0;

    if (state.testAll) {
      allResults.hidden = false;
      renderTestAll(allResults);
    }
    if (state.testAllWorks) {
      allWorksResults.hidden = false;
      renderTestAllWorks(allWorksResults);
    }
    if (app.modelo) renderModelTest(app, appHost);
    else renderWorkTest(app, appHost);
  }

  function renderTestAll(host) {
    const report = state.testAll;
    if (!host || !report) return;
    host.innerHTML = "";
    const panel = el("div", "kjev-test-all-panel");
    const head = el("div", "kjev-test-all-head");
    head.appendChild(el("h3", null, "ALR model test results"));
    const hideBtn = el("button", "kjev-work-btn ghost", "Hide results");
    hideBtn.type = "button";
    hideBtn.addEventListener("click", () => {
      host.hidden = true;
    });
    head.appendChild(hideBtn);
    panel.appendChild(head);

    const summary = el("div", "kjev-res-summary");
    const total = report.gabarito_total || 0;
    const abstained = report.gabarito_abstencoes || 0;
    const decided = total - abstained;
    const correct = report.gabarito_acertos || 0;
    const pct = typeof report.gabarito_pct === "number" ? report.gabarito_pct.toFixed(1) : "n/a";
    const coverage =
      typeof report.gabarito_cobertura === "number"
        ? report.gabarito_cobertura.toFixed(1)
        : "n/a";
    summary.appendChild(
      el("span", "kjev-res-pill ok", `${report.executados}/${report.modelos} models run`),
    );
    summary.appendChild(
      el("span", "kjev-res-pill", `${report.perguntas} questions · ${report.casos} batches`),
    );
    summary.appendChild(
      el("span", "kjev-res-pill", `${correct}/${decided} decided · ${pct}%`),
    );
    summary.appendChild(
      el("span", "kjev-res-pill", `coverage ${coverage}%`),
    );
    summary.appendChild(
      el("span", "kjev-res-pill", `${abstained} abstentions`),
    );
    summary.appendChild(
      el("span", "kjev-res-pill", `${report.latencia_total_ms} ms total`),
    );
    if (report.falhas) {
      summary.appendChild(el("span", "kjev-res-pill erro", `${report.falhas} failures`));
    }
    panel.appendChild(summary);

    const byPrimitive = report.by_primitive || {};
    const primitivesText = ["choice", "noul", "score"]
      .map((kind) => {
        const metrics = byPrimitive[kind];
        if (!metrics || !metrics.total) return `${kind.toUpperCase()}: no labeled cases`;
        const strict =
          metrics.raw_accuracy_strict_pct != null
            ? metrics.raw_accuracy_strict_pct.toFixed(1)
            : "n/a";
        const covered =
          metrics.coverage_pct != null ? metrics.coverage_pct.toFixed(1) : "n/a";
        const mae =
          kind === "score" && metrics.score_mae_on_valid_predictions != null
            ? `, MAE ${metrics.score_mae_on_valid_predictions.toFixed(3)}, within ±0.1 ${
                metrics.score_within_0_1_pct != null
                  ? metrics.score_within_0_1_pct.toFixed(1)
                  : "n/a"
              }%`
            : "";
        return `${kind.toUpperCase()}: strict ${metrics.correct_strict}/${metrics.total} (${strict}%), coverage ${covered}%${mae}`;
      })
      .join(" · ");
    panel.appendChild(el("div", "kjev-test-all-primitives", primitivesText));

    const list = el("div", "kjev-test-all-list");
    for (const item of report.apps || []) {
      const row = el(
        "button",
        `kjev-test-all-row${item.id === state.activeId ? " active" : ""}`,
      );
      row.type = "button";
      row.dataset.id = item.id;
      row.title = `Open ${item.titulo} in the Test on ALR tab`;
      row.appendChild(
        el(
          "span",
          "kjev-test-all-title",
          `${item.n ? `#${String(item.n).padStart(2, "0")} ` : ""}${item.titulo}`,
        ),
      );
      const ok = item.status === "ok";
      row.appendChild(
        el("span", `kjev-test-all-cell ${ok ? "ok" : "erro"}`, item.status || "unknown"),
      );
      row.appendChild(el("span", "kjev-test-all-cell opt", `${item.perguntas ?? 0}Q`));
      const labels = item.gabarito_total
        ? `${item.gabarito_acertos ?? 0}/${item.gabarito_total}`
        : "no key";
      row.appendChild(el("span", "kjev-test-all-cell opt", labels));
      const latency =
        item.latencia_us != null
          ? `${(Number(item.latencia_us) / 1000).toFixed(1)} ms`
          : "";
      row.appendChild(el("span", "kjev-test-all-cell", latency));
      row.addEventListener("click", () => openKjevWorkById(item.id, "test"));
      list.appendChild(row);
    }
    panel.appendChild(list);
    host.appendChild(panel);
  }

  async function runTestAll(button, status) {
    if (button) button.disabled = true;
    state.testAllError = false;
    state.testAllStatus = "Running all models on the ALR engine…";
    if (status) {
      status.className = "kjev-run-status";
      status.textContent = state.testAllStatus;
    }
    try {
      const response = await fetch("/api/v1/kit/test-all", { method: "POST" });
      const data = await response.json();
      if (!response.ok) throw new Error(data.error || `HTTP ${response.status}`);
      state.testAll = data;
      const total = data.gabarito_total || 0;
      const abstained = data.gabarito_abstencoes || 0;
      const decided = total - abstained;
      const pct = typeof data.gabarito_pct === "number" ? data.gabarito_pct.toFixed(1) : "n/a";
      const coverage =
        typeof data.gabarito_cobertura === "number"
          ? data.gabarito_cobertura.toFixed(1)
          : "n/a";
      state.testAllStatus =
        `${data.executados}/${data.modelos} models run · ${data.perguntas} questions · ` +
        `${data.casos} batches · ${data.gabarito_acertos}/${decided} decided (${pct}%) · ` +
        `coverage ${coverage}% · ${abstained} abstentions · ${data.latencia_total_ms} ms total` +
        (data.falhas ? ` · ${data.falhas} failures` : "");
      if (data.falhas) state.testAllError = true;
      if (status) {
        status.className = `kjev-run-status${data.falhas ? " erro" : ""}`;
        status.textContent = state.testAllStatus;
      }
      const host = document.getElementById("kjev-test-all-results");
      if (host) {
        host.hidden = false;
        renderTestAll(host);
        if (typeof host.scrollIntoView === "function") {
          host.scrollIntoView({ block: "start" });
        }
      }
    } catch (err) {
      state.testAllError = true;
      state.testAllStatus = `Model test failed: ${
        err && err.message ? err.message : String(err)
      }`;
      if (status) {
        status.className = "kjev-run-status erro";
        status.textContent = state.testAllStatus;
      }
    } finally {
      if (button) button.disabled = false;
    }
  }

  async function renderModelTest(app, host) {
    host.innerHTML = "";
    host.appendChild(el("p", "kjev-test-hint", "Loading the model examples…"));
    let detail;
    try {
      detail = await loadDetail(app.id);
    } catch (err) {
      host.innerHTML = "";
      host.appendChild(
        el(
          "p",
          "kjev-run-status erro",
          `Could not load this app: ${err && err.message ? err.message : String(err)}`,
        ),
      );
      return;
    }
    if (!state.activeApp || state.activeId !== app.id || state.activeTab !== "test") {
      return;
    }
    if (detail.erro) {
      host.appendChild(el("div", "kjev-notice", `Catalog note: ${detail.erro}`));
    }
    const cases =
      detail.casos && detail.casos.length
        ? detail.casos.map((item, index) => ({
            request: item.request,
            esperado: item.esperado || {},
            name: `Example ${index + 1}`,
            result: null,
          }))
        : detail.smoke
          ? [{ request: detail.smoke, esperado: {}, name: "Schema example", result: null }]
          : [];
    if (!cases.length) {
      host.appendChild(
        el("p", "kjev-notice", "No runnable example is declared for this app."),
      );
      return;
    }
    cases.forEach((item, index) => {
      item.result = state.caseResults.get(`${app.id}:${index}`) || null;
    });
    state.detail = { ...detail, _cases: cases };
    if (state.caseIndex >= cases.length) state.caseIndex = 0;

    const chips = el("div", "kjev-case-chips");
    cases.forEach((item, index) => {
      const count = Object.keys((item.request && item.request.questions) || {}).length;
      const chip = el("button", "kjev-case-chip", `${item.name} · ${count}Q`);
      chip.type = "button";
      chip.dataset.index = String(index);
      if (index === state.caseIndex) chip.classList.add("active");
      chip.addEventListener("click", () => {
        state.caseIndex = index;
        chips.querySelectorAll(".kjev-case-chip").forEach((node) => {
          node.classList.remove("active");
        });
        chip.classList.add("active");
        renderModelCase(app, host);
      });
      chips.appendChild(chip);
    });
    host.appendChild(chips);

    const caseHost = el("div", "kjev-test-case");
    caseHost.id = "kjev-test-case";
    host.appendChild(caseHost);
    renderModelCase(app, host);
  }

  function questionCard(key, question, expected) {
    const card = el("div", "kjev-q-card");
    const head = el("div", "kjev-q-head");
    head.appendChild(el("span", "kjev-q-id", key));
    const kind = question.type || "question";
    head.appendChild(el("span", `kjev-tag ${kind}`, kind.toUpperCase()));
    if (Object.prototype.hasOwnProperty.call(expected || {}, key)) {
      head.appendChild(el("span", "kjev-tag key", "answer key"));
    }
    card.appendChild(head);
    const instructions = question.instructions || question.proposition || "";
    if (instructions) {
      const pre = el("pre", "kjev-q-pre");
      pre.textContent = instructions;
      card.appendChild(pre);
    }
    if (question.proposition && question.instructions) {
      card.appendChild(el("p", "kjev-q-prop", question.proposition));
    }
    if (question.criteria != null) {
      const details = document.createElement("details");
      details.className = "kjev-q-criteria";
      const summary = document.createElement("summary");
      summary.textContent = "Criteria / rubric";
      details.appendChild(summary);
      const pre = el("pre", "kjev-q-pre");
      pre.textContent = JSON.stringify(question.criteria, null, 2);
      details.appendChild(pre);
      card.appendChild(details);
    }
    return card;
  }

  function renderModelCase(app, host) {
    const caseHost = host.querySelector("#kjev-test-case");
    if (!caseHost || !state.detail || !state.detail._cases) return;
    const item = state.detail._cases[state.caseIndex];
    if (!item) return;
    caseHost.innerHTML = "";
    const request = item.request || {};
    const questions = request.questions || {};
    const expected = item.esperado || {};
    const keys = Object.keys(questions).sort((a, b) =>
      a.localeCompare(b, undefined, { numeric: true }),
    );

    const grid = el("div", "kjev-test-grid");
    const stateCol = el("div", "kjev-test-col");
    stateCol.appendChild(el("h3", null, "State (editable)"));
    const stateArea = el("textarea", "kjev-state-editor");
    stateArea.id = "kjev-test-state";
    stateArea.spellcheck = false;
    stateArea.value =
      typeof request.state === "string"
        ? request.state
        : JSON.stringify(request.state, null, 2);
    stateCol.appendChild(stateArea);
    stateCol.appendChild(
      el(
        "p",
        "kjev-test-hint",
        "Edit the state above, then run the questions again. Plain text or JSON is accepted.",
      ),
    );

    const questionsCol = el("div", "kjev-test-col");
    questionsCol.appendChild(el("h3", null, `Questions (${keys.length})`));
    for (const key of keys) {
      questionsCol.appendChild(questionCard(key, questions[key], expected));
    }
    grid.appendChild(stateCol);
    grid.appendChild(questionsCol);
    caseHost.appendChild(grid);

    const actions = el("div", "kjev-test-actions-row");
    const runButton = el("button", "kjev-run-btn", "▶ Run on ALR");
    runButton.type = "button";
    runButton.id = "kjev-test-run";
    const status = el("span", "kjev-run-status", "");
    status.id = "kjev-test-run-status";
    runButton.addEventListener("click", () =>
      runModelCase(app, item, runButton, status),
    );
    actions.appendChild(runButton);
    actions.appendChild(status);
    caseHost.appendChild(actions);

    const resultHost = el("div", "kjev-test-result");
    resultHost.id = "kjev-test-result";
    caseHost.appendChild(resultHost);
    if (item.result) renderModelResult(resultHost, item.result);
  }

  async function runModelCase(app, item, button, status) {
    const area = document.getElementById("kjev-test-state");
    const raw = area ? area.value : "";
    let parsedState;
    try {
      parsedState = JSON.parse(raw);
    } catch {
      parsedState = raw;
    }
    const request = JSON.parse(JSON.stringify(item.request || {}));
    request.state = parsedState;
    button.disabled = true;
    status.className = "kjev-run-status";
    status.textContent = "Running the local ALR engine…";
    try {
      const response = await fetch("/api/v1/kit/run", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          id: app.id,
          case_index: state.caseIndex,
          request,
        }),
      });
      const data = await response.json();
      if (!response.ok) throw new Error(data.error || `HTTP ${response.status}`);
      item.result = data;
      state.caseResults.set(`${app.id}:${state.caseIndex}`, data);
      const host = document.getElementById("kjev-test-result");
      if (host) renderModelResult(host, data);
      let text = `Done in ${data.latencia_us ?? 0} µs`;
      if (data.rotuladas) {
        text += ` · ${data.corretas}/${data.rotuladas} labeled questions correct`;
        if (data.abstencoes) text += ` · ${data.abstencoes} abstained`;
        if (data.incorretas) text += ` · ${data.incorretas} incorrect`;
      } else {
        text += " · example without answer key";
      }
      status.textContent = text;
      if (data.erro) {
        status.className = "kjev-run-status erro";
        status.textContent += ` · error: ${data.erro}`;
      }
    } catch (err) {
      status.className = "kjev-run-status erro";
      status.textContent = `Run failed: ${
        err && err.message ? err.message : String(err)
      }`;
    } finally {
      button.disabled = false;
    }
  }

  function probRow(name, probability) {
    const row = el("div", "kjev-prob-row");
    row.appendChild(el("span", "kjev-prob-name", String(name)));
    const track = el("div", "kjev-prob-track");
    const fill = el("div", "kjev-prob-fill");
    const pct = Math.max(0, Math.min(100, Number(probability) * 100));
    fill.style.width = `${pct.toFixed(1)}%`;
    track.appendChild(fill);
    row.appendChild(track);
    row.appendChild(el("span", "kjev-prob-val", `${pct.toFixed(1)}%`));
    return row;
  }

  function answerBlock(title, answer, kind) {
    const wrap = el("div", "kjev-ans-block");
    wrap.appendChild(el("div", "kjev-ans-title", title));
    if (answer === null || answer === undefined) {
      wrap.appendChild(el("div", "kjev-ans-line", "—"));
      return wrap;
    }
    if (kind === "expected" && Object.prototype.hasOwnProperty.call(answer, "expected")) {
      const value = answer.expected;
      wrap.appendChild(
        el(
          "div",
          "kjev-ans-value expected",
          typeof value === "string" ? `"${value}"` : JSON.stringify(value),
        ),
      );
      return wrap;
    }
    if (answer.type === "noul" || typeof answer.noul === "number") {
      const value = Number(answer.noul ?? 0);
      const verdict =
        Math.abs(value - 0.5) < 1e-6 ? "ABSTAIN" : value >= 0.5 ? "YES" : "NO";
      wrap.appendChild(
        el(
          "div",
          `kjev-ans-value ${value >= 0.5 ? "pos" : "neg"}`,
          `${value.toFixed(3)} · ${verdict}`,
        ),
      );
      return wrap;
    }
    if (answer.type === "choice" || answer.choice !== undefined) {
      const confidence =
        answer.confidence != null
          ? ` · confidence ${(Number(answer.confidence) * 100).toFixed(1)}%`
          : "";
      wrap.appendChild(el("div", "kjev-ans-value", `${answer.choice}${confidence}`));
      const entries = Object.entries(answer.probabilities || {}).sort(
        (a, b) => Number(b[1]) - Number(a[1]),
      );
      for (const [name, p] of entries) wrap.appendChild(probRow(name, p));
      return wrap;
    }
    if (answer.type === "score" || answer.score !== undefined) {
      const confidence =
        answer.confidence != null
          ? ` · confidence ${(Number(answer.confidence) * 100).toFixed(1)}%`
          : "";
      wrap.appendChild(
        el("div", "kjev-ans-value", `score = ${Number(answer.score).toFixed(2)}${confidence}`),
      );
      const entries = Object.entries(answer.probabilities || {}).sort(
        (a, b) => Number(b[1]) - Number(a[1]),
      );
      for (const [name, p] of entries) wrap.appendChild(probRow(name, p));
      if (answer.legend && typeof answer.legend === "object") {
        for (const [key, value] of Object.entries(answer.legend)) {
          wrap.appendChild(el("div", "kjev-ans-line", `${key}: ${value}`));
        }
      }
      return wrap;
    }
    const pre = el("pre", "kjev-q-pre");
    pre.textContent = JSON.stringify(answer, null, 2);
    wrap.appendChild(pre);
    return wrap;
  }

  function renderModelResult(host, data) {
    if (!host) return;
    host.innerHTML = "";
    const summary = el("div", "kjev-res-summary");
    summary.appendChild(el("span", "kjev-res-pill", `${data.perguntas} questions`));
    summary.appendChild(el("span", "kjev-res-pill", `${data.latencia_us ?? 0} µs local`));
    if (data.rotuladas) {
      summary.appendChild(
        el("span", "kjev-res-pill ok", `${data.corretas}/${data.rotuladas} correct`),
      );
      if (data.abstencoes) {
        summary.appendChild(
          el("span", "kjev-res-pill absten", `${data.abstencoes} abstained`),
        );
      }
      if (data.incorretas) {
        summary.appendChild(
          el("span", "kjev-res-pill erro", `${data.incorretas} incorrect`),
        );
      }
    } else {
      summary.appendChild(
        el("span", "kjev-res-pill", "no answer key for this example"),
      );
    }
    host.appendChild(summary);
    if (data.erro) {
      host.appendChild(el("p", "kjev-run-status erro", `Engine error: ${data.erro}`));
    }
    for (const item of data.questions || []) {
      const card = el("div", `kjev-res-card ${item.status}`);
      const head = el("div", "kjev-q-head");
      head.appendChild(el("span", "kjev-q-id", item.id));
      head.appendChild(
        el("span", `kjev-tag ${item.kind || "answer"}`, String(item.kind || "").toUpperCase()),
      );
      const labels = {
        correct: "✓ correct",
        incorrect: "✗ incorrect",
        abstained: "◌ abstained",
        unlabeled: "unlabeled",
      };
      head.appendChild(
        el("span", `kjev-res-badge ${item.status}`, labels[item.status] || item.status),
      );
      card.appendChild(head);
      const body = el("div", "kjev-res-body");
      body.appendChild(answerBlock("ALR answer", item.answer, item.kind));
      if (item.expected !== null && item.expected !== undefined) {
        body.appendChild(answerBlock("Answer key", { expected: item.expected }, "expected"));
      }
      card.appendChild(body);
      host.appendChild(card);
    }
    if (data.response) {
      const details = document.createElement("details");
      details.className = "kjev-raw-response";
      const summaryEl = document.createElement("summary");
      summaryEl.textContent = "Raw ALR response JSON";
      details.appendChild(summaryEl);
      const pre = el("pre", "kjev-q-pre");
      pre.textContent = JSON.stringify(data.response, null, 2);
      details.appendChild(pre);
      host.appendChild(details);
    }
  }

  function renderTestAllWorks(host) {
    if (!host || !state.testAllWorks) return;
    host.innerHTML = "";
    const report = state.testAllWorks;
    const summary = el("div", "kjev-res-summary");
    summary.appendChild(
      el(
        "span",
        `kjev-res-pill ${report.falhas ? "erro" : "ok"}`,
        `${report.executados}/${report.verificaveis} works OK with ALR`,
      ),
    );
    if (report.falhas) {
      summary.appendChild(
        el("span", "kjev-res-pill erro", `${report.falhas} failed`),
      );
    }
    if (report.indisponiveis) {
      summary.appendChild(
        el(
          "span",
          "kjev-res-pill absten",
          `${report.indisponiveis} not testable here`,
        ),
      );
    }
    summary.appendChild(
      el(
        "span",
        "kjev-res-pill",
        `${report.alr_confirmados} ALR calls confirmed`,
      ),
    );
    summary.appendChild(
      el("span", "kjev-res-pill", `${report.latencia_total_ms ?? 0} ms total`),
    );
    summary.appendChild(el("span", "kjev-res-pill", "$0.00"));
    host.appendChild(summary);
    const panel = el("div", "kjev-test-all-panel");
    panel.appendChild(
      el(
        "div",
        "kjev-test-all-primitives",
        "Each work starts only when needed, calls its own HTTP API against the local ALR gateway, stops again, then reports the app response and the ALR evidence. Click a row to open its App tab.",
      ),
    );
    const list = el("div", "kjev-test-all-list");
    for (const item of report.apps || []) {
      const row = el(
        "button",
        `kjev-test-all-row${item.id === state.activeId ? " active" : ""}`,
      );
      row.type = "button";
      row.dataset.id = item.id;
      row.title = `Open ${item.titulo} in the App tab`;
      row.appendChild(
        el(
          "span",
          "kjev-test-all-title",
          `${item.n ? `#${String(item.n).padStart(2, "0")} ` : ""}${item.titulo}`,
        ),
      );
      const ok = item.status === "ok";
      const unavailable = item.status === "unavailable";
      row.appendChild(
        el(
          "span",
          `kjev-test-all-cell ${ok ? "ok" : unavailable ? "warn" : "erro"}`,
          ok ? "ok" : unavailable ? "n/a" : "error",
        ),
      );
      row.appendChild(
        el(
          "span",
          `kjev-test-all-cell ${item.alr_called ? "ok" : "erro"}`,
          item.alr_called ? "ALR ✓" : "no ALR",
        ),
      );
      row.appendChild(
        el(
          "span",
          "kjev-test-all-cell opt",
          unavailable ? "playwright needed" : `${item.steps ?? 0} API steps`,
        ),
      );
      row.appendChild(
        el("span", "kjev-test-all-cell", `${item.latencia_ms ?? 0} ms`),
      );
      row.addEventListener("click", () => openKjevWorkById(item.id, "app"));
      list.appendChild(row);
    }
    panel.appendChild(list);
    host.appendChild(panel);
  }

  async function runTestAllWorks(button, status) {
    if (button) button.disabled = true;
    state.testAllWorksError = false;
    state.testAllWorksStatus = "Starting and testing all interactive works through ALR…";
    if (status) {
      status.className = "kjev-run-status";
      status.textContent = state.testAllWorksStatus;
    }
    try {
      const response = await fetch("/api/v1/kit/test-all-works", {
        method: "POST",
      });
      const data = await response.json();
      if (!response.ok) throw new Error(data.error || `HTTP ${response.status}`);
      state.testAllWorks = data;
      state.testAllWorksStatus =
        `${data.executados}/${data.verificaveis} works OK with ALR · ` +
        `${data.alr_confirmados} ALR calls confirmed · ${data.latencia_total_ms ?? 0} ms total` +
        (data.indisponiveis ? ` · ${data.indisponiveis} not testable` : "") +
        (data.falhas ? ` · ${data.falhas} failed` : "");
      if (data.falhas) state.testAllWorksError = true;
      if (status) {
        status.className = `kjev-run-status${data.falhas ? " erro" : ""}`;
        status.textContent = state.testAllWorksStatus;
      }
      const host = document.getElementById("kjev-test-all-works-results");
      if (host) {
        host.hidden = false;
        renderTestAllWorks(host);
        if (typeof host.scrollIntoView === "function") {
          host.scrollIntoView({ block: "start" });
        }
      }
    } catch (err) {
      state.testAllWorksError = true;
      state.testAllWorksStatus = `Works test failed: ${
        err && err.message ? err.message : String(err)
      }`;
      if (status) {
        status.className = "kjev-run-status erro";
        status.textContent = state.testAllWorksStatus;
      }
    } finally {
      if (button) button.disabled = false;
    }
  }

  function renderWorkTestReport(host, data) {
    if (!host) return;
    host.innerHTML = "";
    const summary = el("div", "kjev-res-summary");
    const ok = data.ok === true;
    const unavailable = data.status === "unavailable";
    summary.appendChild(
      el(
        "span",
        `kjev-res-pill ${ok ? "ok" : unavailable ? "absten" : "erro"}`,
        ok ? "App + ALR OK" : unavailable ? "Not testable here" : "App test failed",
      ),
    );
    if (data.alr_called) {
      summary.appendChild(el("span", "kjev-res-pill ok", "ALR called"));
      if (data.provider) {
        summary.appendChild(el("span", "kjev-res-pill", String(data.provider)));
      }
      if (data.alr_latency_ms != null) {
        summary.appendChild(
          el(
            "span",
            "kjev-res-pill",
            `ALR ${Math.round(Number(data.alr_latency_ms))} ms`,
          ),
        );
      }
    } else if (!unavailable) {
      summary.appendChild(el("span", "kjev-res-pill erro", "ALR not called"));
    }
    summary.appendChild(
      el(
        "span",
        "kjev-res-pill",
        `${(data.steps || []).length} API steps`,
      ),
    );
    summary.appendChild(
      el("span", "kjev-res-pill", `Total ${data.latencia_ms ?? 0} ms`),
    );
    summary.appendChild(el("span", "kjev-res-pill", "$0.00"));
    host.appendChild(summary);
    if (data.reason) {
      host.appendChild(el("div", "kjev-notice", String(data.reason)));
    }
    for (const step of data.steps || []) {
      const card = el("div", `kjev-work-step${step.ok ? "" : " erro"}`);
      const head = el("div", "kjev-work-step-head");
      head.appendChild(el("span", "kjev-work-method", String(step.method || "GET")));
      head.appendChild(el("span", "kjev-work-path", String(step.path || "")));
      head.appendChild(
        el("span", "kjev-work-step-label", String(step.label || "")),
      );
      const stepStatus = el(
        "span",
        "kjev-run-status",
        step.status != null
          ? `HTTP ${step.status} · ${step.latency_ms ?? 0} ms`
          : `${step.latency_ms ?? 0} ms`,
      );
      if (!step.ok) stepStatus.classList.add("erro");
      head.appendChild(stepStatus);
      card.appendChild(head);
      const highlights = Array.isArray(step.highlights)
        ? step.highlights
        : [];
      if (highlights.length) {
        const grid = el("div", "kjev-work-hl-grid");
        for (const item of highlights) {
          const cell = el("div", "kjev-work-hl");
          cell.appendChild(
            el("div", "kjev-work-hl-label", String(item.label || "")),
          );
          cell.appendChild(
            el("div", "kjev-work-hl-value", String(item.value ?? "—")),
          );
          grid.appendChild(cell);
        }
        card.appendChild(grid);
      }
      if (step.error) {
        card.appendChild(el("div", "kjev-run-status erro", String(step.error)));
      }
      const details = document.createElement("details");
      details.className = "kjev-raw-response";
      const summaryEl = document.createElement("summary");
      summaryEl.textContent = "Raw request and response JSON";
      details.appendChild(summaryEl);
      const pre = el("pre", "kjev-q-pre");
      pre.textContent = JSON.stringify(
        {
          request: step.request ?? null,
          response: step.response ?? null,
          status: step.status ?? null,
        },
        null,
        2,
      );
      details.appendChild(pre);
      card.appendChild(details);
      host.appendChild(card);
    }
  }

  async function runWorkTest(app, button, status) {
    button.disabled = true;
    status.className = "kjev-run-status";
    status.textContent = "Starting the app and calling its API through ALR…";
    try {
      const response = await fetch(
        `/api/v1/kit/work/${encodeURIComponent(app.id)}/test`,
        { method: "POST" },
      );
      const data = await response.json();
      if (!response.ok) {
        throw new Error(data.error || data.reason || `HTTP ${response.status}`);
      }
      state.workResults.set(app.id, data);
      const host = document.getElementById("kjev-test-work-result");
      if (host) renderWorkTestReport(host, data);
      if (data.ok) {
        const alr = data.alr_latency_ms != null
          ? ` · ALR ${Math.round(Number(data.alr_latency_ms))} ms`
          : "";
        status.textContent = `App + ALR OK in ${data.latencia_ms ?? 0} ms · ALR called${alr} · $0.00`;
      } else if (data.status === "unavailable") {
        status.textContent = "Not testable in this server image";
      } else {
        status.className = "kjev-run-status erro";
        status.textContent = `App test failed${data.reason ? `: ${data.reason}` : ""}`;
      }
    } catch (err) {
      status.className = "kjev-run-status erro";
      status.textContent = `App test failed: ${
        err && err.message ? err.message : String(err)
      }`;
    } finally {
      button.disabled = false;
    }
  }

  function renderWorkTest(app, host) {
    host.innerHTML = "";
    host.appendChild(
      el(
        "p",
        "kjev-test-hint",
        "This is an interactive work. Run its real API test below to call the app endpoints through the local ALR engine (POST /v1/decide). The work starts only when needed and stops again after the test.",
      ),
    );
    const actions = el("div", "kjev-test-actions-row");
    const openBtn = el("button", "kjev-work-btn ghost", "Open App tab");
    openBtn.type = "button";
    openBtn.id = "kjev-test-open-app";
    openBtn.addEventListener("click", () => setTab("app"));
    actions.appendChild(openBtn);
    const runBtn = el("button", "kjev-run-btn", "▶ Run app API test on ALR");
    runBtn.type = "button";
    runBtn.id = "kjev-test-work-run";
    const status = el("span", "kjev-run-status", "");
    status.id = "kjev-test-work-status";
    runBtn.addEventListener("click", () => runWorkTest(app, runBtn, status));
    actions.appendChild(runBtn);
    actions.appendChild(status);
    host.appendChild(actions);
    const workResultHost = el("div", "kjev-test-result");
    workResultHost.id = "kjev-test-work-result";
    host.appendChild(workResultHost);
    const cached = state.workResults.get(app.id);
    if (cached) renderWorkTestReport(workResultHost, cached);

    const probeRow = el("div", "kjev-test-actions-row");
    const probeBtn = el("button", "kjev-run-btn secondary", "Run ALR gateway check");
    probeBtn.type = "button";
    probeBtn.id = "kjev-test-probe";
    const probeStatus = el("span", "kjev-run-status", "");
    probeStatus.id = "kjev-test-probe-status";
    probeBtn.addEventListener("click", () =>
      runGatewayProbe(app, probeBtn, probeStatus),
    );
    probeRow.appendChild(probeBtn);
    probeRow.appendChild(probeStatus);
    host.appendChild(probeRow);
    const resultHost = el("div", "kjev-test-result");
    resultHost.id = "kjev-test-result";
    host.appendChild(resultHost);
  }

  async function runGatewayProbe(app, button, status) {
    button.disabled = true;
    status.className = "kjev-run-status";
    status.textContent = "Calling the local ALR gateway…";
    const request = {
      app: app.id,
      state: { probe: "ALR Playground interactive work gateway check" },
      questions: {
        probe_noul: {
          type: "noul",
          instructions: "Is this text an ALR Playground gateway probe?",
        },
        probe_choice: {
          type: "choice",
          instructions: "Which kind of request is this?",
          criteria: { probe: "gateway probe", other: "something else" },
        },
        probe_score: {
          type: "score",
          instructions: "Score this request",
          criteria: ["low", "medium", "high"],
        },
      },
    };
    try {
      const response = await fetch("/v1/decide", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(request),
      });
      const data = await response.json();
      if (!response.ok || !data.ok) {
        throw new Error(
          (data.error && data.error.message) || data.error || `HTTP ${response.status}`,
        );
      }
      const host = document.getElementById("kjev-test-result");
      if (host) {
        host.innerHTML = "";
        const summary = el("div", "kjev-res-summary");
        summary.appendChild(el("span", "kjev-res-pill ok", "Gateway OK"));
        summary.appendChild(
          el("span", "kjev-res-pill", `${data.latency_ms ?? 0} ms local`),
        );
        summary.appendChild(
          el("span", "kjev-res-pill", data.provider || "ALR local"),
        );
        summary.appendChild(
          el("span", "kjev-res-pill", `$${Number(data.cost ?? 0).toFixed(2)}`),
        );
        host.appendChild(summary);
        const answers = data.answers || {};
        for (const [qid, answer] of Object.entries(answers)) {
          const card = el("div", "kjev-res-card");
          const head = el("div", "kjev-q-head");
          head.appendChild(el("span", "kjev-q-id", qid));
          const kind = answer && answer.type ? answer.type : "answer";
          head.appendChild(el("span", `kjev-tag ${kind}`, kind.toUpperCase()));
          card.appendChild(head);
          const body = el("div", "kjev-res-body");
          body.appendChild(answerBlock("ALR answer", answer, kind));
          card.appendChild(body);
          host.appendChild(card);
        }
      }
      status.textContent = `Gateway ok in ${data.latency_ms ?? 0} ms · ${
        data.provider || "ALR local"
      } · $0.00`;
    } catch (err) {
      status.className = "kjev-run-status erro";
      status.textContent = `Gateway check failed: ${
        err && err.message ? err.message : String(err)
      }`;
    } finally {
      button.disabled = false;
    }
  }

  async function initKitEmbedded() {
    bindControls();
    if (state.loading || state.loaded) return;
    state.loading = true;
    try {
      const response = await fetch("/api/v1/kit/catalog", {
        cache: "no-store",
      });
      const catalog = await response.json();
      if (!response.ok) throw new Error(catalog.error || `HTTP ${response.status}`);
      state.apps = Array.isArray(catalog.apps) ? catalog.apps : [];
      registerCatalog(state.apps);
      state.loaded = true;

      const params = new URLSearchParams(window.location.search);
      const requestedApp = params.get("kit") || params.get("app");
      const requestedTab = params.get("tab") === "test" ? "test" : "app";
      if (requestedApp) {
        const entry = state.itemsById.get(requestedApp);
        if (entry) {
          window.__activeKitItemId = entry.item.id;
          if (typeof window.selectCategory === "function") {
            window.selectCategory(entry.sectionKey, false);
          }
          if (typeof window.refreshPlaygroundSubmenu === "function") {
            window.refreshPlaygroundSubmenu();
          }
          openKjevWork(entry.item.kitApp, { tab: requestedTab });
        }
      }
    } catch (err) {
      console.error("Could not load the Kit JEV catalog:", err);
    } finally {
      state.loading = false;
    }
  }

  window.openKitJevWork = openKjevWork;
  window.openKitJevWorkById = openKjevWorkById;
  window.setKitJevTab = setTab;
  window.initKitEmbedded = initKitEmbedded;

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", initKitEmbedded);
  } else {
    initKitEmbedded();
  }
})();
