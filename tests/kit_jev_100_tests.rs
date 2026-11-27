//! Valida o catálogo dos 100 apps do Kit JEV dentro do Playground do ALR.
//!
//! O arquivo `data/kit_jev_100.json` é gerado por
//! `node scripts/build_kit_jev_100.mjs` a partir de `examples/kit-jev`.

use alr_cli::kit_jev::{load_catalog, run_all};
use alr_models::jev_playground::JevTypedJudgeEngine;

#[test]
fn test_kit_catalog_has_100_apps_and_83_models() {
    let catalogo = load_catalog().expect("catálogo do Kit JEV deve carregar");
    assert_eq!(catalogo.versao, 1);
    assert_eq!(catalogo.total, 100, "o kit tem exatamente 100 apps");
    assert_eq!(catalogo.apps.len(), 100);
    assert_eq!(catalogo.modelos, 83, "17 obras + 83 modelos = 100 apps");

    let obras = catalogo.apps.iter().filter(|app| !app.modelo).count();
    assert_eq!(obras, 17, "os apps 1 a 17 são obras interativas");
}

#[test]
fn test_all_83_kit_models_run_on_alr_engine() {
    let catalogo = load_catalog().expect("catálogo do Kit JEV deve carregar");
    let engine = JevTypedJudgeEngine::new();
    let relatorio = run_all(&catalogo, &engine);

    assert_eq!(relatorio.modelos, 83);
    assert_eq!(relatorio.executados, 83, "todos os modelos devem executar");
    assert_eq!(relatorio.falhas, 0, "nenhum modelo pode falhar no motor do ALR");
    assert_eq!(relatorio.sem_exemplo, 0);
    assert!(
        relatorio.perguntas >= 2000,
        "o catálogo executa mais de 2000 perguntas tipadas (obtido: {})",
        relatorio.perguntas
    );
    assert!(
        relatorio.gabarito_total >= 1400,
        "o kit declara mais de 1400 respostas de gabarito (obtido: {})",
        relatorio.gabarito_total
    );

    for app in &relatorio.apps {
        assert_eq!(app.status, "ok", "modelo {} falhou: {:?}", app.id, app.erro);
        assert!(app.perguntas > 0, "modelo {} sem perguntas executadas", app.id);
    }
}
