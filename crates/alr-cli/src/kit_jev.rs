//! Catálogo executável dos 100 apps do Kit JEV dentro do Playground do ALR.
//!
//! O arquivo `data/kit_jev_100.json` é gerado por
//! `node scripts/build_kit_jev_100.mjs` a partir de `examples/kit-jev`.
//! Cada modelo traz requisições prontas (exemplos reais do kit) e o gabarito
//! declarado pelo próprio app, permitindo executar e medir todos no ALR.

use alr_models::jev_playground::{JevAnswerOutput, JevDecisionRequest, JevTypedJudgeEngine};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Instant;

/// Catálogo completo (100 apps) com os requests e gabaritos dos modelos.
#[derive(Debug, Clone, Deserialize)]
pub struct KitCatalog {
    pub versao: u32,
    pub gerado_em: String,
    pub origem: String,
    pub total: usize,
    pub modelos: usize,
    pub com_exemplos: usize,
    pub com_gabarito: usize,
    pub apps: Vec<KitApp>,
}

/// Um app do catálogo. Os 17 apps interativos têm `modelo = false`.
#[derive(Debug, Clone, Deserialize)]
pub struct KitApp {
    pub n: u32,
    pub id: String,
    #[serde(rename = "tipo")]
    pub tipo_app: String,
    pub titulo: String,
    pub emoji: String,
    pub categoria: String,
    pub resumo: String,
    #[serde(default)]
    pub modelo: bool,
    #[serde(default)]
    pub motor: Option<String>,
    #[serde(default)]
    pub decisoes: usize,
    #[serde(default)]
    pub origem: Option<String>,
    #[serde(default)]
    pub com_gabarito: bool,
    #[serde(default)]
    pub casos: Vec<KitCase>,
    #[serde(default)]
    pub smoke: Option<JevDecisionRequest>,
    #[serde(default)]
    pub erro: Option<String>,
}

/// Um lote de exemplo real do kit, com o gabarito por pergunta quando existe.
#[derive(Debug, Clone, Deserialize)]
pub struct KitCase {
    pub request: JevDecisionRequest,
    #[serde(default)]
    pub esperado: HashMap<String, serde_json::Value>,
}

/// Carrega o catálogo do disco (raiz do repositório ou pasta do crate).
pub fn load_catalog() -> Result<KitCatalog, String> {
    let mut ultimo_erro = String::from("data/kit_jev_100.json não encontrado");
    for caminho in ["data/kit_jev_100.json", "../../data/kit_jev_100.json"] {
        let Ok(raw) = std::fs::read_to_string(caminho) else {
            continue;
        };
        return serde_json::from_str(&raw)
            .map_err(|e| format!("data/kit_jev_100.json inválido: {e}"));
    }
    ultimo_erro
        .push_str(" — gere com `node scripts/build_kit_jev_100.mjs` (fonte: examples/kit-jev)");
    Err(ultimo_erro)
}

/// Resumo devolvido por `GET /api/v1/kit/catalog` (sem os requests pesados).
#[derive(Debug, Serialize)]
pub struct KitCatalogResumo {
    pub total: usize,
    pub modelos: usize,
    pub com_exemplos: usize,
    pub com_gabarito: usize,
    pub gerado_em: String,
    pub origem: String,
    pub apps: Vec<KitAppResumo>,
}

#[derive(Debug, Serialize)]
pub struct KitAppResumo {
    pub n: u32,
    pub id: String,
    pub tipo: String,
    pub titulo: String,
    pub emoji: String,
    pub categoria: String,
    pub resumo: String,
    pub modelo: bool,
    pub motor: Option<String>,
    pub decisoes: usize,
    pub origem: Option<String>,
    pub com_gabarito: bool,
    pub casos: usize,
    pub executavel: bool,
    pub erro: Option<String>,
}

impl KitCatalog {
    pub fn resumo(&self) -> KitCatalogResumo {
        KitCatalogResumo {
            total: self.total,
            modelos: self.modelos,
            com_exemplos: self.com_exemplos,
            com_gabarito: self.com_gabarito,
            gerado_em: self.gerado_em.clone(),
            origem: self.origem.clone(),
            apps: self
                .apps
                .iter()
                .map(|app| KitAppResumo {
                    n: app.n,
                    id: app.id.clone(),
                    tipo: app.tipo_app.clone(),
                    titulo: app.titulo.clone(),
                    emoji: app.emoji.clone(),
                    categoria: app.categoria.clone(),
                    resumo: app.resumo.clone(),
                    modelo: app.modelo,
                    motor: app.motor.clone(),
                    decisoes: app.decisoes,
                    origem: app.origem.clone(),
                    com_gabarito: app.com_gabarito,
                    casos: app.casos.len(),
                    executavel: app.modelo && (app.smoke.is_some() || !app.casos.is_empty()),
                    erro: app.erro.clone(),
                })
                .collect(),
        }
    }
}

/// Resultado da execução dos 83 modelos no motor local do ALR.
#[derive(Debug, Serialize)]
pub struct KitTestReport {
    pub total_apps: usize,
    pub modelos: usize,
    pub executados: usize,
    pub falhas: usize,
    pub sem_exemplo: usize,
    pub com_gabarito: usize,
    pub perguntas: usize,
    pub casos: usize,
    pub gabarito_total: usize,
    pub gabarito_acertos: usize,
    pub gabarito_abstencoes: usize,
    pub gabarito_cobertura: f64,
    pub gabarito_pct: f64,
    pub latencia_total_ms: u64,
    pub apps: Vec<KitAppResult>,
}

#[derive(Debug, Serialize)]
pub struct KitAppResult {
    pub n: u32,
    pub id: String,
    pub titulo: String,
    pub categoria: String,
    pub motor: Option<String>,
    pub origem: String,
    pub status: String,
    pub decisoes: usize,
    pub perguntas: usize,
    pub casos: usize,
    pub gabarito_total: usize,
    pub gabarito_acertos: usize,
    pub gabarito_abstencoes: usize,
    pub gabarito_cobertura: Option<f64>,
    pub gabarito_pct: Option<f64>,
    pub latencia_us: u64,
    pub erro: Option<String>,
}

/// Executa todos os modelos do catálogo no motor do ALR.
///
/// - Modelos com exemplos reais rodam todos os casos gerados do kit.
/// - Modelos sem exemplo fixo rodam o request de schema.
/// - O gabarito declarado pelo app é comparado com a resposta local (choice,
///   noul >= 0.5 e score arredondado com tolerância de 1 nível).
pub fn run_all(catalog: &KitCatalog, engine: &JevTypedJudgeEngine) -> KitTestReport {
    let inicio = Instant::now();
    let mut resultados = Vec::with_capacity(catalog.modelos);
    let mut perguntas = 0usize;
    let mut casos = 0usize;
    let mut gabarito_total = 0usize;
    let mut gabarito_acertos = 0usize;
    let mut gabarito_abstencoes = 0usize;
    let mut executados = 0usize;
    let mut falhas = 0usize;
    let mut sem_exemplo = 0usize;

    for app in catalog.apps.iter().filter(|app| app.modelo) {
        let mut res = KitAppResult {
            n: app.n,
            id: app.id.clone(),
            titulo: app.titulo.clone(),
            categoria: app.categoria.clone(),
            motor: app.motor.clone(),
            origem: app.origem.clone().unwrap_or_else(|| "schema".to_string()),
            status: "ok".to_string(),
            decisoes: app.decisoes,
            perguntas: 0,
            casos: 0,
            gabarito_total: 0,
            gabarito_acertos: 0,
            gabarito_abstencoes: 0,
            gabarito_cobertura: None,
            gabarito_pct: None,
            latencia_us: 0,
            erro: None,
        };
        let app_inicio = Instant::now();

        let pedidos: Vec<&JevDecisionRequest> = if !app.casos.is_empty() {
            app.casos.iter().map(|c| &c.request).collect()
        } else if let Some(smoke) = &app.smoke {
            vec![smoke]
        } else {
            Vec::new()
        };

        if pedidos.is_empty() {
            res.status = "sem_exemplo".to_string();
            res.erro = app
                .erro
                .clone()
                .or_else(|| Some("modelo sem exemplo executável".to_string()));
            sem_exemplo += 1;
            res.latencia_us = app_inicio.elapsed().as_micros() as u64;
            resultados.push(res);
            continue;
        }

        for (indice, pedido) in pedidos.iter().enumerate() {
            res.casos += 1;
            casos += 1;
            res.perguntas += pedido.questions.len();
            perguntas += pedido.questions.len();
            match engine.evaluate(pedido) {
                Ok(resposta) => {
                    if let Some(caso) = app.casos.get(indice) {
                        for (chave, esperado) in &caso.esperado {
                            res.gabarito_total += 1;
                            gabarito_total += 1;
                            let Some(pergunta) = pedido.questions.get(chave) else {
                                continue;
                            };
                            let Some(ans) = resposta.answers.get(chave) else {
                                continue;
                            };
                            match confere(ans, esperado, &pergunta.r#type) {
                                KitMatch::Correct => {
                                    res.gabarito_acertos += 1;
                                    gabarito_acertos += 1;
                                }
                                KitMatch::Abstain => {
                                    res.gabarito_abstencoes += 1;
                                    gabarito_abstencoes += 1;
                                }
                                KitMatch::Incorrect => {}
                            }
                        }
                    }
                }
                Err(erro) => {
                    if res.erro.is_none() {
                        res.status = "erro".to_string();
                        res.erro = Some(erro.to_string());
                    }
                }
            }
        }

        if res.status == "ok" {
            executados += 1;
        } else {
            falhas += 1;
        }
        if res.gabarito_total > 0 {
            let decididos = res.gabarito_total - res.gabarito_abstencoes;
            res.gabarito_cobertura = Some((decididos as f64 / res.gabarito_total as f64) * 100.0);
            res.gabarito_pct = if decididos > 0 {
                Some((res.gabarito_acertos as f64 / decididos as f64) * 100.0)
            } else {
                None
            };
        }
        res.latencia_us = app_inicio.elapsed().as_micros() as u64;
        resultados.push(res);
    }

    KitTestReport {
        total_apps: catalog.total,
        modelos: catalog.modelos,
        executados,
        falhas,
        sem_exemplo,
        com_gabarito: catalog.com_gabarito,
        perguntas,
        casos,
        gabarito_total,
        gabarito_acertos,
        gabarito_abstencoes,
        gabarito_cobertura: if gabarito_total > 0 {
            ((gabarito_total - gabarito_abstencoes) as f64 / gabarito_total as f64) * 100.0
        } else {
            0.0
        },
        gabarito_pct: if gabarito_total > gabarito_abstencoes {
            (gabarito_acertos as f64 / (gabarito_total - gabarito_abstencoes) as f64) * 100.0
        } else {
            0.0
        },
        latencia_total_ms: inicio.elapsed().as_millis() as u64,
        apps: resultados,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KitMatch {
    Correct,
    Incorrect,
    Abstain,
}

/// Compara uma resposta com o gabarito. `Noul` exatamente 0,5 é abstenção
/// (não é “sim” nem “não”) e por isso fica fora da acurácia condicionada à cobertura.
fn confere(answer: &JevAnswerOutput, esperado: &serde_json::Value, tipo: &str) -> KitMatch {
    if let serde_json::Value::Array(alternativas) = esperado {
        if alternativas
            .iter()
            .any(|alt| confere(answer, alt, tipo) == KitMatch::Correct)
        {
            return KitMatch::Correct;
        }
        if alternativas
            .iter()
            .any(|alt| confere(answer, alt, tipo) == KitMatch::Abstain)
        {
            return KitMatch::Abstain;
        }
        return KitMatch::Incorrect;
    }
    match tipo {
        "choice" => {
            let want = esperado.as_str().unwrap_or_default();
            if matches!(answer, JevAnswerOutput::Choice { choice, .. } if choice == want) {
                KitMatch::Correct
            } else {
                KitMatch::Incorrect
            }
        }
        "noul" => {
            let JevAnswerOutput::Noul { noul } = answer else {
                return KitMatch::Incorrect;
            };
            if (*noul - 0.5).abs() < 1e-6 {
                return KitMatch::Abstain;
            }
            let want = esperado
                .as_bool()
                .or_else(|| esperado.as_i64().map(|n| n != 0))
                .unwrap_or(false);
            if (*noul >= 0.5) == want {
                KitMatch::Correct
            } else {
                KitMatch::Incorrect
            }
        }
        "score" => {
            let Some(want) = esperado.as_f64() else {
                return KitMatch::Incorrect;
            };
            if matches!(answer, JevAnswerOutput::Score { score, .. } if ((*score as f64).round() - want).abs() <= 1.0)
            {
                KitMatch::Correct
            } else {
                KitMatch::Incorrect
            }
        }
        _ => KitMatch::Incorrect,
    }
}

/// Página `/kit` do Playground: catálogo dos 100 apps e teste dos modelos no ALR.
pub fn render_kit_page() -> &'static str {
    KIT_PAGE
}

const KIT_PAGE: &str = r#####"<!DOCTYPE html>
<html lang="pt-BR">
<head>
    <meta charset="UTF-8">
    <meta name="viewport" content="width=device-width, initial-scale=1.0">
    <title>Kit JEV 100 | Playground ALR</title>
    <style>
        :root {
            --bg: #05080a; --panel: #0b0f14; --card: #0f141a; --input: #0e1318;
            --border: #19202a; --border-active: #2b3644; --text: #f1f5f9;
            --muted: #8b9bb4; --lime: #bbfb00; --cyan: #38bdf8; --green: #10b981;
            --amber: #f59e0b; --red: #f87171;
        }
        * { box-sizing: border-box; }
        body {
            margin: 0; background: var(--bg); color: var(--text);
            font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, Arial, sans-serif;
            min-height: 100vh;
        }
        header {
            position: sticky; top: 0; z-index: 5; backdrop-filter: blur(10px);
            background: rgba(5, 8, 10, 0.92); border-bottom: 1px solid var(--border);
            padding: 20px 28px; display: flex; flex-wrap: wrap; gap: 16px;
            align-items: center; justify-content: space-between;
        }
        h1 { margin: 0; font-size: 20px; display: flex; align-items: center; gap: 10px; }
        h1 .badge {
            background: var(--lime); color: #05080a; border-radius: 8px;
            font-size: 12px; font-weight: 800; padding: 4px 8px;
        }
        .sub { margin: 4px 0 0; color: var(--muted); font-size: 13px; }
        .acoes { display: flex; gap: 10px; align-items: center; flex-wrap: wrap; }
        a.voltar { color: var(--muted); font-size: 13px; text-decoration: none; }
        a.voltar:hover { color: var(--text); }
        button {
            border: 0; border-radius: 10px; padding: 11px 16px; font-size: 14px;
            font-weight: 700; cursor: pointer; background: var(--lime); color: #05080a;
        }
        button:disabled { opacity: .6; cursor: progress; }
        main { padding: 22px 28px 60px; max-width: 1500px; margin: 0 auto; }
        .kpis { display: grid; grid-template-columns: repeat(auto-fit, minmax(170px, 1fr)); gap: 12px; margin-bottom: 20px; }
        .kpi { background: var(--panel); border: 1px solid var(--border); border-radius: 12px; padding: 14px 16px; }
        .kpi .rotulo { color: var(--muted); font-size: 11px; text-transform: uppercase; letter-spacing: .6px; }
        .kpi .valor { font-size: 22px; font-weight: 800; margin-top: 6px; }
        .kpi .valor small { font-size: 12px; color: var(--muted); font-weight: 500; }
        .status-linha { color: var(--muted); font-size: 13px; margin: 0 0 16px; min-height: 18px; }
        .status-linha.erro { color: var(--red); }
        .secao-titulo { display: flex; align-items: baseline; gap: 10px; margin: 26px 0 12px; }
        .secao-titulo h2 { font-size: 15px; margin: 0; }
        .secao-titulo span { color: var(--muted); font-size: 12px; }
        .grade { display: grid; grid-template-columns: repeat(auto-fill, minmax(280px, 1fr)); gap: 10px; }
        .app {
            background: var(--card); border: 1px solid var(--border); border-radius: 12px;
            padding: 13px 14px; display: flex; flex-direction: column; gap: 8px;
            transition: border-color .15s ease;
        }
        .app:hover { border-color: var(--border-active); }
        .app .topo { display: flex; gap: 10px; align-items: flex-start; }
        .app .emoji { font-size: 22px; line-height: 1.1; }
        .app .titulo { font-size: 13.5px; font-weight: 700; margin: 0; }
        .app .num { color: var(--muted); font-size: 11px; font-family: ui-monospace, Menlo, Consolas, monospace; }
        .app .resumo { color: var(--muted); font-size: 12px; line-height: 1.45; margin: 0; }
        .tags { display: flex; flex-wrap: wrap; gap: 6px; }
        .tag {
            font-size: 10.5px; padding: 3px 7px; border-radius: 999px;
            background: rgba(56, 189, 248, .08); color: var(--cyan); border: 1px solid rgba(56, 189, 248, .25);
        }
        .tag.obra { background: rgba(139, 155, 180, .08); color: var(--muted); border-color: var(--border); }
        .tag.gab { background: rgba(187, 251, 0, .07); color: var(--lime); border-color: rgba(187, 251, 0, .25); }
        .resultado { font-size: 11.5px; font-family: ui-monospace, Menlo, Consolas, monospace; color: var(--muted); }
        .resultado.ok { color: var(--green); }
        .resultado.erro { color: var(--red); }
        .resultado.sem { color: var(--amber); }
        .rodape { color: var(--muted); font-size: 12px; margin-top: 28px; line-height: 1.6; }
        code { color: var(--cyan); font-size: 12px; }
    </style>
</head>
<body>
<header>
    <div>
        <h1>Kit JEV 100 <span class="badge">ALR</span></h1>
        <p class="sub">Os 100 apps do kit — 83 modelos de decisão executáveis no motor local do ALR.</p>
    </div>
    <div class="acoes">
        <a class="voltar" href="/">← Playground</a>
        <button id="btn-testar">Testar os 83 modelos com o ALR</button>
    </div>
</header>
<main>
    <div class="kpis" id="kpis">
        <div class="kpi"><div class="rotulo">Apps no catálogo</div><div class="valor" id="kpi-total">—</div></div>
        <div class="kpi"><div class="rotulo">Modelos JEV</div><div class="valor" id="kpi-modelos">—</div></div>
        <div class="kpi"><div class="rotulo">Com exemplos reais</div><div class="valor" id="kpi-exemplos">—</div></div>
        <div class="kpi"><div class="rotulo">Com gabarito</div><div class="valor" id="kpi-gabarito">—</div></div>
        <div class="kpi"><div class="rotulo">Execução no ALR</div><div class="valor" id="kpi-exec">—</div></div>
    </div>
    <p class="status-linha" id="status">Carregando o catálogo do kit…</p>
    <div id="secoes"></div>
    <p class="rodape">
        Fonte: <code>examples/kit-jev</code>, o mesmo kit de 100 apps. Cada modelo é montado pelo
        próprio <code>lib/decidir.mjs</code> do kit e executado pelo motor tipado do ALR
        (choice, noul, score) em CPU local. O gabarito é o declarado pelo app; quando existe,
        o percentual mostra o acerto do motor local.
    </p>
</main>
<script>
const estado = { apps: [], resultados: new Map() };

function el(tag, classe, texto) {
    const node = document.createElement(tag);
    if (classe) node.className = classe;
    if (texto != null) node.textContent = texto;
    return node;
}

function render() {
    const secoes = document.getElementById('secoes');
    secoes.innerHTML = '';
    const modelos = estado.apps.filter((a) => a.modelo);
    const obras = estado.apps.filter((a) => !a.modelo);
    secoes.appendChild(secao('Modelos JEV executáveis', `${modelos.length} apps de decisão tipada`, modelos));
    secoes.appendChild(secao('Apps interativos (obras)', `${obras.length} apps completos do kit`, obras));
}

function secao(titulo, legenda, apps) {
    const wrap = document.createElement('section');
    const head = el('div', 'secao-titulo');
    head.appendChild(el('h2', null, titulo));
    head.appendChild(el('span', null, legenda));
    wrap.appendChild(head);
    const grade = el('div', 'grade');
    for (const app of apps) grade.appendChild(card(app));
    wrap.appendChild(grade);
    return wrap;
}

function card(app) {
    const node = el('article', 'app');
    const topo = el('div', 'topo');
    topo.appendChild(el('div', 'emoji', app.emoji || '•'));
    const info = el('div');
    const titulo = el('p', 'titulo', app.titulo);
    info.appendChild(titulo);
    info.appendChild(el('span', 'num', `#${String(app.n).padStart(2, '0')} · ${app.categoria}`));
    topo.appendChild(info);
    node.appendChild(topo);
    node.appendChild(el('p', 'resumo', app.resumo));

    const tags = el('div', 'tags');
    if (!app.modelo) {
        tags.appendChild(el('span', 'tag obra', 'obra interativa'));
    } else {
        tags.appendChild(el('span', 'tag', app.motor || 'modelo'));
        tags.appendChild(el('span', 'tag', `${app.decisoes} decisões`));
        if (app.casos > 0) tags.appendChild(el('span', 'tag', `${app.casos} lotes de exemplo`));
        if (app.com_gabarito) tags.appendChild(el('span', 'tag gab', 'com gabarito'));
        if (!app.executavel) tags.appendChild(el('span', 'tag obra', 'sem exemplo'));
    }
    node.appendChild(tags);

    const res = estado.resultados.get(app.id);
    if (res) {
        const linha = el('div', `resultado ${res.status === 'ok' ? 'ok' : res.status === 'erro' ? 'erro' : 'sem'}`);
        if (res.status === 'ok') {
            let texto = `ALR ok · ${res.perguntas} perguntas em ${res.latencia_us} µs`;
            if (res.gabarito_total) {
                const decididos = res.gabarito_total - (res.gabarito_abstencoes || 0);
                texto += ` · gabarito ${res.gabarito_acertos}/${decididos} decididos (${(res.gabarito_pct ?? 0).toFixed(1)}%)`;
                if (res.gabarito_abstencoes) texto += `, ${res.gabarito_abstencoes} abstenções`;
            }
            linha.textContent = texto;
        } else if (res.status === 'sem_exemplo') {
            linha.textContent = 'sem exemplo executável (apenas catálogo)';
        } else {
            linha.textContent = `erro: ${res.erro || 'falha ao executar'}`;
        }
        node.appendChild(linha);
    }
    return node;
}

async function carregar() {
    const status = document.getElementById('status');
    try {
        const r = await fetch('/api/v1/kit/catalog');
        if (!r.ok) throw new Error(`HTTP ${r.status}`);
        const c = await r.json();
        estado.apps = c.apps || [];
        document.getElementById('kpi-total').textContent = c.total;
        document.getElementById('kpi-modelos').textContent = c.modelos;
        document.getElementById('kpi-exemplos').textContent = c.com_exemplos;
        document.getElementById('kpi-gabarito').textContent = c.com_gabarito;
        status.textContent = `Gerado em ${new Date(c.gerado_em).toLocaleString('pt-BR')} · ${c.origem}`;
        render();
    } catch (err) {
        status.className = 'status-linha erro';
        status.textContent = `Não foi possível carregar o catálogo: ${err.message}`;
    }
}

async function testarTodos() {
    const botao = document.getElementById('btn-testar');
    const status = document.getElementById('status');
    botao.disabled = true;
    status.className = 'status-linha';
    status.textContent = 'Executando os 83 modelos no motor do ALR…';
    try {
        const r = await fetch('/api/v1/kit/test-all', { method: 'POST' });
        const dados = await r.json();
        if (!r.ok) throw new Error(dados.error || `HTTP ${r.status}`);
        estado.resultados = new Map((dados.apps || []).map((a) => [a.id, a]));
        document.getElementById('kpi-exec').innerHTML =
            `${dados.executados}<small>/${dados.modelos} ok</small>`;
        status.textContent =
            `${dados.executados}/${dados.modelos} modelos executados · ` +
            `${dados.perguntas} perguntas · ${dados.casos} lotes · ` +
            `${dados.gabarito_acertos}/${dados.gabarito_total - dados.gabarito_abstencoes} decididos ` +
            `(${dados.gabarito_pct.toFixed(1)}%) · cobertura ${dados.gabarito_cobertura.toFixed(1)}% · ` +
            `${dados.gabarito_abstencoes} abstenções · ${dados.latencia_total_ms} ms no total` +
            (dados.falhas ? ` · ${dados.falhas} falhas` : '');
        if (dados.falhas) status.className = 'status-linha erro';
        render();
    } catch (err) {
        status.className = 'status-linha erro';
        status.textContent = `Falha no teste dos modelos: ${err.message}`;
    } finally {
        botao.disabled = false;
    }
}

document.getElementById('btn-testar').addEventListener('click', testarTodos);
carregar();
</script>
</body>
</html>
"#####;
