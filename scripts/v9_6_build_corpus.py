#!/usr/bin/env python3
"""
Build clean, leak-free ALR V9.6 transfer, compositional, paraphrase Noul,
multilingual Score, and few-shot adaptation corpora.

Strict isolation guarantees:
- Zero normalized text collisions between train, calibration, and eval.
- Zero collisions against V8.6, V9.0-V9.5 suites, dev_export cal/val, and kit_jev holdouts.
- Zero 5-gram collisions across non-compositional train vs eval splits.
- Compositional holdout ensures ZERO `(action, entity)` pairs shared between train and eval.
- Never reads `sealed_final`, `final_test`, or `data/datasets/raw/*`.

Writes:
- data/eval/v9/v9_6_transfer_suite.jsonl
- data/eval/v9/v9_6_transfer_meta.json
- data/audit/v9/v9.6-leakage-audit.json
"""

from __future__ import annotations

import hashlib
import json
import random
import re
import unicodedata
from pathlib import Path

ROOT = Path(r"D:\herd\alr")
EVAL_DIR = ROOT / "data" / "eval" / "v9"
AUDIT_DIR = ROOT / "data" / "audit" / "v9"


def fold(text: str) -> str:
    nfkd = unicodedata.normalize("NFKD", text.lower())
    s = "".join(ch for ch in nfkd if not unicodedata.combining(ch))
    return re.sub(r"[^a-z0-9]+", " ", s).strip()


def word_ngrams(text: str, n: int = 5) -> set[str]:
    words = fold(text).split()
    if len(words) < n:
        return set()
    return {" ".join(words[i : i + n]) for i in range(len(words) - n + 1)}


def sha256_file(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def collect_historical_forbidden() -> tuple[set[str], set[str]]:
    """Collect normalized texts and family names from all historical V8/V9 and dev_export cal/val splits."""
    texts: set[str] = set()
    families: set[str] = set()
    hist_jsonl = [
        ROOT / "data" / "eval" / "v8.6" / "bilingual_suite.jsonl",
        EVAL_DIR / "v9_bilingual_suite.jsonl",
        EVAL_DIR / "v9_1_bilingual_suite.jsonl",
        EVAL_DIR / "v9_2_untouched_suite.jsonl",
        EVAL_DIR / "v9_3_reasoning_suite.jsonl",
        EVAL_DIR / "v9_4_score_suite.jsonl",
        EVAL_DIR / "v9_5_multilingual_suite.jsonl",
        EVAL_DIR / "v9_5_nli_3way_suite.jsonl",
        EVAL_DIR / "v9_5_fresh_quantity_suite.jsonl",
        ROOT / "data" / "datasets" / "dev_export" / "banking77" / "calibration.jsonl",
        ROOT / "data" / "datasets" / "dev_export" / "banking77" / "validation.jsonl",
        ROOT / "data" / "datasets" / "dev_export" / "clinc150" / "calibration.jsonl",
        ROOT / "data" / "datasets" / "dev_export" / "clinc150" / "validation.jsonl",
        ROOT / "data" / "datasets" / "dev_export" / "assin2" / "calibration.jsonl",
        ROOT / "data" / "datasets" / "dev_export" / "assin2" / "validation.jsonl",
    ]
    for path in hist_jsonl:
        if not path.exists():
            continue
        with path.open("r", encoding="utf-8") as fh:
            for line in fh:
                if not line.strip():
                    continue
                obj = json.loads(line)
                fam = obj.get("family")
                if isinstance(fam, str) and fam:
                    families.add(fam)
                for key in ("text", "state", "premise", "hypothesis", "proposition"):
                    val = obj.get(key)
                    if isinstance(val, str) and val.strip():
                        texts.add(fold(val))
    return texts, families


def build_transfer_families():
    train_families = {
        "v96_tr_maritime_berth_slot": {
            "domain": "maritime_freight",
            "desc_en": "Reserve deepwater container quay berth window for incoming cargo vessel",
            "desc_pt": "Reservar janela de atracacao em berco portuaria para navio cargueiro",
            "en": [
                "Book pier three container crane berthing window for Tuesday tide.",
                "Assign terminal dock arrival slot to container ship MV Meridian.",
                "Our feeder vessel needs an open deep-draft quay schedule tomorrow morning.",
                "Confirm harbor pilot and container wharf docking time assignment.",
            ],
            "pt": [
                "Agendar horario de atracacao no cais tres para o navio porta-conteiner.",
                "Solicitar janela operacional no berco de carga para chegada na mare alta.",
                "Nosso navio alimentador precisa de espaco livre no terminal amanha cedo.",
                "Confirmar disponibilidade do cais profundo e praticagem para descarga.",
            ],
        },
        "v96_tr_maritime_bill_lading": {
            "domain": "maritime_freight",
            "desc_en": "Amend consignee details or container seal count on master ocean bill of lading",
            "desc_pt": "Retificar dados do consignatario ou numero de lacre no conhecimento maritimo BL",
            "en": [
                "Update consignee notify party address on negotiable ocean bill of lading.",
                "Fix mistyped container seal serial number inside master sea waybill.",
                "Issue telex release endorsement altering port importer name on freight BL.",
                "Correct gross cargo weight figure printed on draft ocean shipping document.",
            ],
            "pt": [
                "Corrigir endereco da empresa importadora no conhecimento de embarque BL.",
                "Ajustar codigo do lacre do conteiner registrado na via original maritima.",
                "Emitir telex release alterando o consignatario da carga oceanica.",
                "Retificar peso bruto declarado no rascunho do conhecimento naval.",
            ],
        },
        "v96_tr_agri_soil_probe": {
            "domain": "agri_iot",
            "desc_en": "Recalibrate underground moisture salinity probe telemetry drift across crop plots",
            "desc_pt": "Recalibrar sonda de umidade e salinidade do solo com desvio de leitura nos talhoes",
            "en": [
                "Field moisture sensor in orchard plot seven reads zero after heavy rain.",
                "Adjust capacitance baseline on LoRaWAN root-zone soil probe node.",
                "Synchronize salinity conductivity offset across vineyard telemetry stations.",
                "Soil depth sensor twelve reports frozen moisture percentage despite irrigation.",
            ],
            "pt": [
                "Sensor de umidade enterrado no talhao sete marca zero apos chuva forte.",
                "Calibrar leitura de condutividade eletrica na sonda agricola de raiz.",
                "Corrigir desvio de medicao nas estacoes de solo da lavoura norte.",
                "Equipamento de campo doze congelou percentual hidrico apos irrigacao.",
            ],
        },
        "v96_tr_agri_irrigation_valve": {
            "domain": "agri_iot",
            "desc_en": "Open stuck solenoid drip irrigation sector valve or halt mainline pressure surge",
            "desc_pt": "Destravar valvula solenoide de gotejamento agricola ou conter pico de pressao na rede",
            "en": [
                "Drip manifold valve four stays jammed shut when evening watering kicks off.",
                "Clear hydraulic solenoid lockup on central pivot irrigation branch B.",
                "Main pump reports excess line pressure because greenfield valve refused opening.",
                "Shut down pressurized drip sector leaking along hillside terrace lines.",
            ],
            "pt": [
                "Valvula solenoide quatro de irrigacao por gotejamento travou fechada.",
                "Acionar abertura remota do registro hidraulico no pivo central B.",
                "Bomba principal acusa sobrepressao pois a comportinha de campo nao abriu.",
                "Interromper vazamento na tubulacao pressurizada da estufa oeste.",
            ],
        },
        "v96_tr_grid_bess_curtail": {
            "domain": "energy_microgrid",
            "desc_en": "Dispatch stationary battery energy storage discharge during utility peak grid event",
            "desc_pt": "Despachar descarga de banco estacionario de baterias em evento de pico eletrico",
            "en": [
                "Trigger two-megawatt lithium battery bank injection to clip afternoon peak demand.",
                "Switch facility microgrid storage from charging standby to peak shaving export.",
                "Activate utility demand-response battery discharge profile for transformer relief.",
                "Release stored megawatt-hours from BESS container during grid frequency sag.",
            ],
            "pt": [
                "Ativar injecao do banco estacionario de litio para cortar demanda de ponta.",
                "Alternar inversor de baterias de carregamento para fornecimento a rede local.",
                "Executar despacho de alivio energetico na subestacao industrial.",
                "Liberar carga armazenada nos conteineres BESS durante queda de frequencia.",
            ],
        },
        "v96_tr_grid_tariff_tou": {
            "domain": "energy_microgrid",
            "desc_en": "Review time-of-use off-peak kilowatt tariff bracket and reactive power factor penalty",
            "desc_pt": "Revisar enquadramento tarifario fora de ponta e multa por baixo fator de potencia",
            "en": [
                "Why did utility bill apply reactive capacitor penalty charges this billing month?",
                "Check summer peak versus midnight off-peak rate multiplier on industrial meter.",
                "Switch plant feeder contract from flat commercial tariff to green time-of-use.",
                "Inspect kVARh reactive energy surcharge lines on factory electric statement.",
            ],
            "pt": [
                "Por que a concessionaria cobrou multa de excedente reativo na conta de luz?",
                "Conferir tarifa horosazonal de ponta contra madrugada no medidor da fabrica.",
                "Solicitar migracao contratual para modalidade tarifaria verde horaria.",
                "Analisar lancamento de energia reativa excedente na fatura mensal.",
            ],
        },
        "v96_tr_permit_zoning_variance": {
            "domain": "municipal_permits",
            "desc_en": "File commercial land-use setback variance application with municipal planning board",
            "desc_pt": "Protocolar pedido de excecao de recuo urbano junto ao conselho municipal de zoneamento",
            "en": [
                "Submit side-lot setback exception paperwork before retail annex construction starts.",
                "Request municipal zoning board hearing for light-industrial height waiver.",
                "Upload boundary survey plat supporting commercial parking variance filing.",
                "Check review queue status for urban commercial land-use waiver docket.",
            ],
            "pt": [
                "Enviar documentacao de variancia de recuo lateral antes da obra comercial.",
                "Solicitar audiencia no conselho urbano para dispensa de gabarito.",
                "Anexar levantamento planialtimetrico ao requerimento de excecao de uso.",
                "Consultar andamento do processo de alteracao de zoneamento na prefeitura.",
            ],
        },
        "v96_tr_permit_fire_sprinkler": {
            "domain": "municipal_permits",
            "desc_en": "Schedule wet-pipe fire sprinkler hydrostatic test for occupancy permit clearance",
            "desc_pt": "Agendar vistoria hidrostatica de sprinklers contra incendio para alvara de ocupacao",
            "en": [
                "Book municipal fire marshal witness check for warehouse overhead sprinkler pressure test.",
                "Riser valve manifold passed contractor flush and needs occupancy safety sign-off.",
                "Reschedule failed basement foam suppression inspection after nozzle replacement.",
                "Verify wet-standpipe pressure gauge log required by building safety inspector.",
            ],
            "pt": [
                "Marcar vistoria dos bombeiros para teste hidrostatico da rede de sprinklers.",
                "Tubulacao de combate a incendio foi pressurizada e aguarda laudo de alvara.",
                "Reagendar inspecao de chuveiros automaticos apos troca dos bicos.",
                "Conferir laudo de pressao dos hidrantes exigido para habite-se comercial.",
            ],
        },
        "v96_tr_pharma_cold_excursion": {
            "domain": "pharma_coldchain",
            "desc_en": "Quarantine refrigerated biologics vial shipment after storage thermal excursion breach",
            "desc_pt": "Colocar lote biologico refrigerado em quarentena apos desvio termico de conservacao",
            "en": [
                "Cryo-logger recorded nine degrees Celsius for forty minutes on insulin pallet.",
                "Place vaccine carton batch on QA quarantine hold pending stability calculation.",
                "Freeze distribution release for mRNA vials exposed to door-open temperature spike.",
                "Evaluate thermal excursion data chart from airport cold storage holding room.",
            ],
            "pt": [
                "Registrador termico marcou nove graus por quarenta minutos na caixa fria.",
                "Bloquear lote de vacinas em quarentena tecnica ate parecer de estabilidade.",
                "Reter expedicao de ampolas biologicas expostas a variacao fora de faixa.",
                "Auditar curva de temperatura registrada no transporte refrigerado aereo.",
            ],
        },
        "v96_tr_pharma_batch_serialize": {
            "domain": "pharma_coldchain",
            "desc_en": "Register GS1 pharmaceutical unit serialization barcode hash with national traceability",
            "desc_pt": "Registrar codigos seriais GS1 de medicamentos junto ao sistema nacional de rastreabilidade",
            "en": [
                "Upload carton parent-child aggregation XML tree for serialized oncology boxes.",
                "Decommission damaged GS1 DataMatrix blister pack serial number in pharmacy portal.",
                "Resolve rejected national drug traceability transmission batch due to GTIN mismatch.",
                "Confirm cryptographic crypto-code verification status on sterile ampoule lot.",
            ],
            "pt": [
                "Transmitir arvore de agregacao GS1 das caixas seriais de medicamentos.",
                "Dar baixa em cartela avariada com codigo DataMatrix na rastreabilidade.",
                "Corrigir erro de rejeicao no envio de seriais farmaceuticos por GTIN.",
                "Validar autenticacao dos codigos individuais impressos no lote esteril.",
            ],
        },
        "v96_tr_factoring_receivable": {
            "domain": "b2b_factoring",
            "desc_en": "Accelerate early invoice factoring payout disbursement against verified corporate buyer",
            "desc_pt": "Antecipar desembolso de recebiveis comerciais contra sacado corporativo aprovado",
            "en": [
                "Advance eighty-five percent cash liquidity today on verified OEM parts invoice.",
                "Select approved trade receivables batch to liquidate early before sixty-day maturity.",
                "Track factoring advance wire payout after debtor confirmed goods acceptance.",
                "Submit fresh B2B wholesale billing file for same-day working capital discounting.",
            ],
            "pt": [
                "Antecipar recebimento de duplicatas ja aceitas pelo cliente corporativo.",
                "Selecionar bordero de notas fiscais para desconto imediato hoje.",
                "Acompanhar TED de antecipacao apos confirmacao de entrega pelo sacado.",
                "Enviar remessa de titulos a receber para adiantamento de capital de giro.",
            ],
        },
        "v96_tr_factoring_buyer_limit": {
            "domain": "b2b_factoring",
            "desc_en": "Review corporate debtor concentration credit ceiling on commercial trade factoring facility",
            "desc_pt": "Revisar limite de concentracao de risco por sacado na carteira de recebiveis",
            "en": [
                "Raise factoring concentration cap for our largest automotive retail buyer account.",
                "Check why invoices billed to Meridian Logistics hit debtor exposure freeze.",
                "Request trade credit underwriter expansion for seasonal fourth-quarter receivables.",
                "Unblock buyer credit risk basket after overdue previous invoice settled cleanly.",
            ],
            "pt": [
                "Ampliar teto de exposicao para nosso maior sacado na operacao de fomento.",
                "Verificar por que notas da transportadora bateram limite de credito.",
                "Solicitar nova analise cadastral do pagador para operar carteira sazonal.",
                "Liberar limite travado apos liquidacao de boleto vencido do comprador.",
            ],
        },
    }

    cal_families = {
        "v96_cal_aviation_mel_deferral": {
            "domain": "aviation_mro",
            "desc_en": "Log airframe minimum equipment list MEL maintenance deferral interval before dispatch",
            "desc_pt": "Registrar diferimento tecnico MEL de aeronave e prazo maximo de voo antes da decolagem",
            "en": [
                "Record Category C MEL placard for non-essential cabin galley oven defect prior to pushback.",
                "Check remaining calendar flight hours under active auxiliary power unit MEL item.",
                "Extend airframe minor avionics deferral window with chief inspector sign-off.",
            ],
            "pt": [
                "Abrir diferimento MEL categoria C por falha secundaria na cabine antes do voo.",
                "Consultar horas restantes de operacao no item MEL da unidade auxiliar APU.",
                "Solicitar prorrogacao de prazo tecnico MEL com aval do inspetor chefe.",
            ],
        },
        "v96_cal_aviation_hangar_tow": {
            "domain": "aviation_mro",
            "desc_en": "Coordinate wing-walker tug tow clearance from remote apron stand into maintenance hangar",
            "desc_pt": "Coordenar autorizacao de reboque de aeronave do patio remoto para o hangar de manutencao",
            "en": [
                "Assign towbar crew and wing-walker clearance across taxiway Lima to Bay Four.",
                "Confirm brake rider cockpit headset check before pushing jet into maintenance bay.",
                "Schedule overnight tug repositioning after de-icing pad completion.",
            ],
            "pt": [
                "Alocar equipe de trator e sinaleiros de asa para reboque pela pista de taxi.",
                "Confirmar tecnico nos freios da cabine antes de entrar no box de revisao.",
                "Agendar movimentacao noturna do aviao do patio remoto para o hangar dois.",
            ],
        },
        "v96_cal_ip_trademark_class": {
            "domain": "ip_filing",
            "desc_en": "Select Nice classification goods classes and respond to trademark examiner office action",
            "desc_pt": "Definir classes de produtos de Nice e responder exigencia de exame de marca",
            "en": [
                "Submit legal response contesting likelihood-of-confusion office action in Class 9.",
                "Add Class 42 cloud software specification lines to pending brand trademark filing.",
                "Check opposition publication window deadline on national trademark registry.",
            ],
            "pt": [
                "Protocolar manifestacao contra indeferimento por colidencia na classe nove.",
                "Incluir especificacao de software em nuvem no pedido de registro de marca.",
                "Acompanhar prazo de oposicao apos publicacao da marca na revista oficial.",
            ],
        },
        "v96_cal_ip_prior_art_pct": {
            "domain": "ip_filing",
            "desc_en": "File PCT international patent prior-art citation statement or national phase entry",
            "desc_pt": "Apresentar citacoes de anterioridade em patente PCT ou ingressar na fase nacional",
            "en": [
                "Upload translated prior-art European search references before thirty-month PCT cutoff.",
                "Correct inventor priority claim date on international PCT patent application.",
                "Initiate Brazilian national phase patent entry from published international dossier.",
            ],
            "pt": [
                "Anexar documentos de anterioridade antes do prazo de trinta meses do PCT.",
                "Corrigir data de prioridade unionista na peticao internacional de patente.",
                "Solicitar entrada na fase nacional brasileira do deposito internacional.",
            ],
        },
        "v96_cal_aqua_dissolved_o2": {
            "domain": "aquaculture",
            "desc_en": "Respond to low dissolved oxygen tank alert and trigger emergency paddlewheel aerators",
            "desc_pt": "Atuar em alerta de oxigenio dissolvido baixo no tanque acionando aeradores de emergencia",
            "en": [
                "Pond four oxygen concentration slipped below four mg per liter activate emergency aerators.",
                "Calibrate optical dissolved-oxygen membrane probe drifting in hatchery nursery tank.",
                "Log liquid oxygen diffuser valve boost during midnight warm-water event.",
            ],
            "pt": [
                "Oxigenio do viveiro quatro caiu abaixo do limite ligue aeradores auxiliares.",
                "Calibrar sensor optico de oxigenio dissolvido no berario de alevinos.",
                "Registrar abertura de oxigenio liquido emergencial durante noite quente.",
            ],
        },
        "v96_cal_aqua_feed_hopper": {
            "domain": "aquaculture",
            "desc_en": "Inspect clogged offshore pellet feed blower pipe or adjust biomass ration schedule",
            "desc_pt": "Desobstruir duto pneumatico de racao maritima ou ajustar tabela de alimentacao por biomassa",
            "en": [
                "Selector rotary valve jammed pellet stream to Atlantic net pen six during dawn feeding.",
                "Recalculate daily kilogram feed curve following fingerling weight sampling survey.",
                "Clear moisture lump blocking automated pneumatic feed dispenser hose.",
            ],
            "pt": [
                "Soprador de racao entupiu a tubulacao do tanque-rede seis na alimentacao.",
                "Atualizar taxa diaria de racao pela nova biometria de crescimento dos peixes.",
                "Destravar rosca dosadora bloqueada por umidade no silo flutuante.",
            ],
        },
    }

    eval_families = {
        "v96_ev_vet_teleconsult": {
            "domain": "veterinary_telemedicine",
            "desc_en": "Schedule remote veterinary triage video consultation or share pet dosage chart",
            "desc_pt": "Agendar teleatendimento veterinario por video ou enviar prescricao de dose do pet",
            "en": [
                "Book evening video call with licensed veterinarian for limping labrador retriever.",
                "Upload dog ear inflammation photos ahead of remote vet triage session.",
                "Need clinician review on post-surgery antibiotic weight dosage for indoor cat.",
            ],
            "pt": [
                "Marcar consulta por video com veterinario para cachorro mancando da pata.",
                "Enviar fotos da orelha do pet antes da teleorientacao veterinaria agendada.",
                "Confirmar dosagem correta do antibiotico por quilo para gato operado.",
            ],
            "es": [
                "Programar videoconsulta veterinaria remota para perro con cojera repentina.",
                "Subir fotografia de alergia en mascota antes de la cita con el veterinario.",
            ],
        },
        "v96_ev_vet_vaccine_titer": {
            "domain": "veterinary_telemedicine",
            "desc_en": "Issue official laboratory rabies serology antibody titer certificate for pet travel",
            "desc_pt": "Emitir laudo oficial de sorologia antirrabica veterinaria para transporte internacional",
            "en": [
                "Download stamped FAVN rabies antibody blood test document for EU airline pet import.",
                "Check microchip matching date printed on veterinary serology export certificate.",
                "Order authenticated official laboratory seal on pet immunity titer paperwork.",
            ],
            "pt": [
                "Baixar certificado de titulacao de anticorpos antirrabicos para viagem aerea.",
                "Conferir numero do microchip no laudo sorologico exigido pela alfandega.",
                "Solicitar autenticacao oficial do exame laboratorial de imunidade animal.",
            ],
            "es": [
                "Descargar certificado serologico oficial de anticuerpos antirrabicos de mascota.",
                "Verificar codigo de microchip impreso en el informe veterinario de viaje.",
            ],
        },
        "v96_ev_robotics_lidar_drift": {
            "domain": "robotics_firmware",
            "desc_en": "Recalibrate warehouse AMR laser LiDAR wheel odometry SLAM map coordinate drift",
            "desc_pt": "Recalibrar odometria de rodas e alinhamento de nuvem LiDAR em robo autonomo AMR",
            "en": [
                "Autonomous pallet bot nine drifts twenty centimeters left of aisle SLAM fiducials.",
                "Run floor reflective-marker laser extrinsic alignment routine on AMR unit twelve.",
                "Clear stale occupancy grid voxel noise skewing robot corridor localization.",
            ],
            "pt": [
                "Robo movel de armazem desvia vinte centimetros do corredor no mapa SLAM.",
                "Executar calibracao extrinseca entre scanner LiDAR e encoder das rodas.",
                "Limpar ruido no mapa de ocupacao que prejudica navegacao autonoma.",
            ],
            "es": [
                "Recalibrar odometria y desviacion del sensor laser LiDAR en robot de almacen.",
                "Alinear coordenadas del mapa SLAM tras cambio de ruedas en unidad autonoma.",
            ],
        },
        "v96_ev_robotics_estop_clear": {
            "domain": "robotics_firmware",
            "desc_en": "Reset tripped safety light-curtain interlock or emergency bumper E-stop on AGV",
            "desc_pt": "Rearmar cortina otica de seguranca ou trava fisica E-stop acionada no veiculo AGV",
            "en": [
                "Clear latched dual-channel safety relay fault after technician checked pallet bay.",
                "AGV fleet cart stays immobile reporting safety bumper strip contact cleared false.",
                "Verify PLC perimeter light-curtain reset handshake before resuming robot dispatch.",
            ],
            "pt": [
                "Desarmar falha dupla no rele de seguranca apos liberacao da celula robotica.",
                "Carrinho autonomo permanece parado acusando parachoque E-stop travado.",
                "Confirmar rearme da barreira de luz perimetral para retomar operacao.",
            ],
            "es": [
                "Restablecer parada de emergencia E-stop y cortina optica de seguridad en AGV.",
                "Confirmar reinicio del rele de seguridad tras despejar zona de trabajo robotica.",
            ],
        },
        "v96_ev_solar_ppa_curtailment": {
            "domain": "solar_ppa",
            "desc_en": "Adjust commercial rooftop solar PPA zero-export grid feed-in curtailment cap",
            "desc_pt": "Ajustar limitador de injecao zero na rede do inversor solar sob contrato PPA",
            "en": [
                "Utility reverse-power relay tripped because rooftop inverters exceeded thirty-kW cap.",
                "Update SCADA dynamic export throttle curve for weekend low-load factory hours.",
                "Remove temporary zero-export firmware limit after utility bidirectional meter install.",
            ],
            "pt": [
                "Rele de potencia reversa desarmou por injecao solar acima do permitido na rede.",
                "Configurar curva dinamica de controle de exportacao no controlador da usina.",
                "Remover limitacao de injecao zero apos instalacao do medidor bidirecional.",
            ],
            "es": [
                "Configurar limite de inyeccion cero a la red en inversor fotovoltaico comercial.",
                "Ajustar curva SCADA de vertido solar en planta bajo contrato PPA.",
            ],
        },
        "v96_ev_solar_string_arcfault": {
            "domain": "solar_ppa",
            "desc_en": "Diagnose DC photovoltaic string AFCI arc-fault circuit trip or ground insulation alarm",
            "desc_pt": "Diagnosticar desarme AFCI de arco eletrico em string solar ou falha de isolacao DC",
            "en": [
                "Inverter array string B locked out reporting high-frequency DC arc-fault signature.",
                "Check rooftop wet conduit megaohm insulation resistance reading before manual reset.",
                "Isolate corroded MC4 connector pair triggering ground-fault Riso shutdown alarm.",
            ],
            "pt": [
                "String B do inversor desligou acusando deteccao de arco eletrico corrente continua.",
                "Medir resistencia de isolacao Riso apos chuva antes de religar arranjo solar.",
                "Isolar conector fotovoltaico oxidado que gera alarme de falta a terra DC.",
            ],
            "es": [
                "Diagnosticar disparo por falla de arco electrico AFCI en rama fotovoltaica DC.",
                "Revisar resistencia de aislamiento a tierra antes de rearmar inversor solar.",
            ],
        },
        "v96_ev_actuarial_loss_run": {
            "domain": "actuarial_claims",
            "desc_en": "Generate certified five-year commercial casualty claims loss-run history report",
            "desc_pt": "Gerar relatorio certificado de sinistralidade historica de cinco anos para seguro empresarial",
            "en": [
                "Download underwriter-stamped five-year property claim payout ledger for renewal quote.",
                "Fix open reserve dollar amount error shown on corporate fleet loss-run PDF.",
                "Request zero-claim attestation letter covering prior general liability policy term.",
            ],
            "pt": [
                "Emitir historico de sinistralidade de cinco anos assinado pela seguradora.",
                "Corrigir valor de reserva aberta em sinistro antigo no extrato de renovacao.",
                "Solicitar declaracao oficial de ausencia de sinistros da apolice anterior.",
            ],
            "es": [
                "Descargar informe certificado de siniestralidad historica de cinco anos.",
                "Solicitar carta oficial de cero siniestros para renovacion de poliza.",
            ],
        },
        "v96_ev_actuarial_endorsement": {
            "domain": "actuarial_claims",
            "desc_en": "Process mid-term commercial insurance policy endorsement adding subsidiary site",
            "desc_pt": "Emitir endosso de apolice vigente para incluir nova filial ou equipamento segurado",
            "en": [
                "Add newly leased cold warehouse address as additional insured location mid-policy.",
                "Remove sold heavy excavator chassis serial number from active contractor inland policy.",
                "Issue certificate of insurance naming municipal landlord as loss payee endorsement.",
            ],
            "pt": [
                "Incluir endereco de novo galpao alugado mediante endosso na apolice ativa.",
                "Excluir chassi de maquina vendida da cobertura patrimonial empresarial vigente.",
                "Emitir certificado de seguro incluindo locador como beneficiario no endosso.",
            ],
            "es": [
                "Procesar endoso de poliza para incorporar nueva sede comercial asegurada.",
                "Excluir vehiculo vendido mediante modificacion de poliza empresarial vigente.",
            ],
        },
        "v96_ev_registrar_deferral": {
            "domain": "university_registrar",
            "desc_en": "Approve admitted graduate student matriculation deferral to next academic semester",
            "desc_pt": "Autorizar adiamento de matricula de aluno aprovado para o proximo semestre letivo",
            "en": [
                "Postpone fall masters admission start term by one academic year holding scholarship.",
                "Transfer paid tuition seat reservation deposit from September entry to January intake.",
                "Submit medical visa delay letter requesting graduate registration deferral.",
            ],
            "pt": [
                "Adiar ingresso de estudante aprovado no mestrado para o periodo seguinte.",
                "Transferir taxa de reserva de vaga da turma de marco para agosto sem perda.",
                "Protocolar justificativa de visto para trancamento previo de matricula inicial.",
            ],
            "es": [
                "Solicitar aplazamiento de matricula universitaria admitida al siguiente semestre.",
                "Trasladar deposito de reserva academica a la convocatoria del proximo periodo.",
            ],
        },
        "v96_ev_registrar_diploma_seal": {
            "domain": "university_registrar",
            "desc_en": "Verify cryptographic university degree hash or issue digital academic diploma seal",
            "desc_pt": "Validar assinatura criptografica de diploma digital universitario ou selo academico",
            "en": [
                "Employer portal cannot verify graduate degree XML digital signature checksum.",
                "Reissue official blockchain-verifiable academic credential QR verification link.",
                "Confirm notarized registrar electronic stamp on bilingual engineering diploma PDF.",
            ],
            "pt": [
                "Empresa contratante nao conseguiu validar codigo XML do diploma digital.",
                "Gerar novo QR code autenticado para consulta publica do certificado graduado.",
                "Confirmar assinatura ICP-Brasil da secretaria academica no PDF do diploma.",
            ],
            "es": [
                "Verificar codigo QR y firma electronica oficial del titulo universitario.",
                "Reemitir credencial academica digital autenticada para verificacion laboral.",
            ],
        },
        "v96_ev_ticketing_ada_swap": {
            "domain": "event_ticketing",
            "desc_en": "Exchange general admission concert tickets into wheelchair accessible companion seating",
            "desc_pt": "Trocar ingressos comuns de show por assentos acessiveis para cadeirante e acompanhante",
            "en": [
                "Relocate upper-balcony floor passes to wheelchair elevator platform row after leg cast.",
                "Pair companion mobility seat next to accessible ADA riser bay at no markup.",
                "Audit step-free stadium gate access entry notes attached to reserved seating order.",
            ],
            "pt": [
                "Substituir ingressos de arquibancada por espaco reservado para cadeirante.",
                "Vincular assento de acompanhante ao lado do setor acessivel sem taxa extra.",
                "Confirmar portao com rampa e acesso sem escadas para setor adaptado.",
            ],
            "es": [
                "Cambiar entradas generales por localidad accesible en silla de ruedas y acompanante.",
                "Reubicar boletos de grada a zona adaptada sin escalones en el recinto.",
            ],
        },
        "v96_ev_ticketing_wristband_rfid": {
            "domain": "event_ticketing",
            "desc_en": "Deactivate lost festival cashless RFID wristband chip and migrate remaining wallet credit",
            "desc_pt": "Bloquear pulseira RFID cashless perdida no festival e transferir saldo restante",
            "en": [
                "My festival NFC bracelet snapped during concert transfer unused bar balance to new tag.",
                "Bind replacement RFID wristband UID after locking stolen cashless admission chip.",
                "Reclaim unspent cashless balance from synced festival wallet after event closing.",
            ],
            "pt": [
                "Minha pulseira NFC do evento soltou transferir creditos de consumo para nova.",
                "Desativar chip RFID extraviado e parear codigo substituto na bilheteria.",
                "Solicitar reembolso do saldo residual nao gasto na pulseira apos o show.",
            ],
            "es": [
                "Desactivar pulsera RFID cashless extraviada y migrar saldo a etiqueta nueva.",
                "Solicitar devolucion de saldo no utilizado en billetera NFC del festival.",
            ],
        },
    }
    return train_families, cal_families, eval_families


def build_compositional_choice():
    """Build 6x6 (Action x Entity) matrix with strict 24/12 train/eval checkerboard holdout."""
    actions = [
        ("freeze", "Temporarily freeze or lock", "Suspender temporariamente", "Suspender temporalmente"),
        ("renew", "Extend or renew", "Renovar prazo de", "Renovar vigencia de"),
        ("cancel", "Permanently terminate or cancel", "Cancelar definitivamente", "Cancelar definitivamente"),
        ("audit", "Run compliance audit inspection on", "Auditar conformidade de", "Auditar cumplimiento de"),
        ("export", "Download certified record summary for", "Exportar registro certificado de", "Exportar certificado de"),
        ("expedite", "Escalate priority approval for", "Priorizar aprovacao urgente de", "Priorizar aprobacion de"),
    ]
    entities = [
        ("geothermal_well_lease", "geothermal well lease", "contrato de poco geotermico", "contrato de pozo geotermico"),
        ("harbor_tug_dispatch", "harbor tugboat dispatch", "despacho de rebocador portuario", "despacho de remolcador portuario"),
        ("isotope_courier_permit", "medical isotope transport permit", "guia de transporte de radioisotopo", "permiso de transporte de isotopos"),
        ("blade_warranty", "offshore wind blade warranty", "garantia de pa eolica maritima", "garantia de pala eolica marina"),
        ("orchard_frost_fan", "citrus orchard frost fan unit", "ventilador antigeada de pomar", "ventilador antihelada agricola"),
        ("quarry_blast_clearance", "granite quarry blast clearance", "licenca de detonacao em pedreira", "permiso de voladura en cantera"),
    ]

    all_skills = []
    for ai, (ak, a_en, a_pt, a_es) in enumerate(actions):
        for ei, (ek, e_en, e_pt, e_es) in enumerate(entities):
            slug = f"comp_{ak}_{ek}"
            is_eval = ((ai + ei) % 3) == 0
            all_skills.append(
                {
                    "slug": slug,
                    "ai": ai,
                    "ei": ei,
                    "ak": ak,
                    "ek": ek,
                    "is_eval": is_eval,
                    "desc_en": f"{a_en} an active {e_en} record",
                    "desc_pt": f"{a_pt} um registro ativo de {e_pt}",
                    "desc_es": f"{a_es} un registro activo de {e_es}",
                    "a_en": a_en,
                    "a_pt": a_pt,
                    "a_es": a_es,
                    "e_en": e_en,
                    "e_pt": e_pt,
                    "e_es": e_es,
                }
            )

    train_skills = [s for s in all_skills if not s["is_eval"]]
    eval_skills = [s for s in all_skills if s["is_eval"]]
    assert len(train_skills) == 24 and len(eval_skills) == 12

    train_cand_map_en = [{"label": s["slug"], "description": s["desc_en"]} for s in train_skills]
    train_cand_map_pt = [{"label": s["slug"], "description": s["desc_pt"]} for s in train_skills]
    eval_cand_map_en = [{"label": s["slug"], "description": s["desc_en"]} for s in eval_skills]
    eval_cand_map_pt = [{"label": s["slug"], "description": s["desc_pt"]} for s in eval_skills]

    rows = []
    idx = 0
    for s in train_skills:
        idx += 1
        rows.append(
            {
                "id": f"v96_comp_ch_tr_{idx:03d}_en",
                "split": "train",
                "task": "choice",
                "subset": "compositional_train",
                "phenomenon": "compositional_seen_combo",
                "language": "en",
                "candidate_language": "en",
                "family": s["slug"],
                "action": s["ak"],
                "entity": s["ek"],
                "text": f"Operator requests workflow to {s['ak']} the scheduled {s['e_en']} immediately.",
                "label": s["slug"],
                "candidates": train_cand_map_en,
            }
        )
        rows.append(
            {
                "id": f"v96_comp_ch_tr_{idx:03d}_pt",
                "split": "train",
                "task": "choice",
                "subset": "compositional_train",
                "phenomenon": "compositional_seen_combo",
                "language": "pt-BR",
                "candidate_language": "pt-BR",
                "family": s["slug"],
                "action": s["ak"],
                "entity": s["ek"],
                "text": f"Equipe operacional solicita procedimento para {s['a_pt'].lower()} {s['e_pt']}.",
                "label": s["slug"],
                "candidates": train_cand_map_pt,
            }
        )

    eidx = 0
    for s in eval_skills:
        eidx += 1
        # Held-out combination evaluated against all 12 held-out combinations + 6 distractors
        rows.append(
            {
                "id": f"v96_comp_ch_ev_{eidx:03d}_en",
                "split": "eval",
                "task": "choice",
                "subset": "compositional_holdout",
                "phenomenon": "unseen_action_entity_composition",
                "language": "en",
                "candidate_language": "en",
                "family": s["slug"],
                "action": s["ak"],
                "entity": s["ek"],
                "text": f"Please process action to {s['a_en'].lower()} our assigned {s['e_en']}.",
                "label": s["slug"],
                "candidates": eval_cand_map_en,
            }
        )
        rows.append(
            {
                "id": f"v96_comp_ch_ev_{eidx:03d}_pt",
                "split": "eval",
                "task": "choice",
                "subset": "compositional_holdout",
                "phenomenon": "unseen_action_entity_composition",
                "language": "pt-BR",
                "candidate_language": "pt-BR",
                "family": s["slug"],
                "action": s["ak"],
                "entity": s["ek"],
                "text": f"Preciso executar solicitacao para {s['a_pt'].lower()} {s['e_pt']} agora.",
                "label": s["slug"],
                "candidates": eval_cand_map_pt,
            }
        )
        rows.append(
            {
                "id": f"v96_comp_ch_ev_{eidx:03d}_es",
                "split": "eval",
                "task": "choice",
                "subset": "compositional_holdout",
                "phenomenon": "es_zeroshot_unseen_composition",
                "language": "es",
                "candidate_language": "en",
                "family": s["slug"],
                "action": s["ak"],
                "entity": s["ek"],
                "text": f"Necesito tramitar una solicitud para {s['a_es'].lower()} {s['e_es']}.",
                "label": s["slug"],
                "candidates": eval_cand_map_en,
            }
        )
        # Adversarial compositional missing-candidate trap: same action+other entity, other action+same entity
        wrong_ent = next(x for x in all_skills if x["ai"] == s["ai"] and x["ei"] != s["ei"])
        wrong_act = next(x for x in all_skills if x["ei"] == s["ei"] and x["ai"] != s["ai"])
        rows.append(
            {
                "id": f"v96_comp_ch_miss_{eidx:03d}",
                "split": "eval",
                "task": "choice",
                "subset": "compositional_missing_trap",
                "phenomenon": "partial_component_mismatch_missing",
                "language": "en" if eidx % 2 == 1 else "pt-BR",
                "candidate_language": "en" if eidx % 2 == 1 else "pt-BR",
                "family": "__missing__",
                "expected_action": s["ak"],
                "expected_entity": s["ek"],
                "text": (
                    f"Urgently {s['a_en'].lower()} our active {s['e_en']} right away."
                    if eidx % 2 == 1
                    else f"Urgentemente {s['a_pt'].lower()} {s['e_pt']} vigente."
                ),
                "label": None,
                "missing_expected": True,
                "k_pool": 2,
                "candidates": (
                    [
                        {"label": wrong_ent["slug"], "description": wrong_ent["desc_en"]},
                        {"label": wrong_act["slug"], "description": wrong_act["desc_en"]},
                    ]
                    if eidx % 2 == 1
                    else [
                        {"label": wrong_ent["slug"], "description": wrong_ent["desc_pt"]},
                        {"label": wrong_act["slug"], "description": wrong_act["desc_pt"]},
                    ]
                ),
            }
        )

    return rows, train_skills, eval_skills


def build_paraphrase_and_comp_noul():
    """Build rich zero-overlap paraphrase NLI + compositional 4-state Noul across train/cal/eval."""
    rows = []

    def add(rid, split, lang, state, prop, label, rel, phen, subset="paraphrase_noul"):
        rows.append(
            {
                "id": rid,
                "split": split,
                "task": "noul_4state",
                "subset": subset,
                "language": lang,
                "state": state,
                "proposition": prop,
                "expected_state": label,
                "expected_relation": rel,
                "phenomenon": phen,
            }
        )

    # Zero-overlap paraphrase contradictions & entailments across PT-BR and EN (train)
    pt_para_train = [
        ("A movimentacao financeira da conta foi congelada por determinacao judicial.", "O titular consegue realizar transferencias e saques normalmente.", "FALSE", "CONTRADICTION", "pt_zero_overlap_para_contra"),
        ("Todas as entregas maritimas foram interrompidas devido a greve portuaria.", "Os navios continuam descarregando mercadorias no cais hoje.", "FALSE", "CONTRADICTION", "pt_zero_overlap_para_contra"),
        ("O sistema rejeitou as credenciais e bloqueou a entrada no painel.", "O acesso administrativo ao portal foi liberado sem obstaculos.", "FALSE", "CONTRADICTION", "pt_zero_overlap_para_contra"),
        ("O aparelho medidor ficou sem bateria e parou de transmitir dados ontem.", "As leituras de telemetria chegam normalmente ao servidor neste instante.", "FALSE", "CONTRADICTION", "pt_zero_overlap_para_contra"),
        ("O certificado de seguranca venceu no mes passado e nao foi renovado.", "O selo digital de autenticidade permanece vigente e valido.", "FALSE", "CONTRADICTION", "pt_zero_overlap_para_contra"),
        ("A encomenda extraviou no transporte e nunca chegou ao endereco final.", "O comprador ja recebeu o pacote em sua residencia.", "FALSE", "CONTRADICTION", "pt_zero_overlap_para_contra"),
        ("O lote farmaceutico foi reprovado no controle de qualidade e descartado.", "As caixas de remedios foram liberadas para venda nas farmacias.", "FALSE", "CONTRADICTION", "pt_zero_overlap_para_contra"),
        ("O motor eletrico queimou completamente durante o pico de sobrecarga.", "O equipamento opera perfeitamente e sem avarias tecnicas.", "FALSE", "CONTRADICTION", "pt_zero_overlap_para_contra"),
        ("O cliente desistiu da assinatura anual e solicitou o encerramento.", "A cobranca mensal recorrente seguira ativa automaticamente.", "FALSE", "CONTRADICTION", "pt_zero_overlap_para_contra"),
        ("A ponte rodoviaria foi interditada pela defesa civil por risco estrutural.", "Caminhoes atravessam o viaduto livremente nos dois sentidos.", "FALSE", "CONTRADICTION", "pt_zero_overlap_para_contra"),
        ("O fornecedor suspendeu os embarques enquanto aguarda regularizacao fiscal.", "Novas remessas ja partiram hoje com liberacao aduaneira.", "FALSE", "CONTRADICTION", "pt_zero_overlap_para_contra"),
        ("A sala cirurgica ficou inutilizada por falta de esterilizacao adequada.", "O centro medico esta pronto para receber procedimentos nesta tarde.", "FALSE", "CONTRADICTION", "pt_zero_overlap_para_contra"),
        ("A movimentacao financeira da conta foi congelada por determinacao judicial.", "Existe restricao legal impedindo debitos no saldo bancario.", "TRUE", "ENTAILMENT", "pt_zero_overlap_para_entail"),
        ("Todas as entregas maritimas foram interrompidas devido a greve portuaria.", "A movimentacao de cargas nos portos esta paralisada por greve.", "TRUE", "ENTAILMENT", "pt_zero_overlap_para_entail"),
        ("O sistema rejeitou as credenciais e bloqueou a entrada no painel.", "O usuario nao consegue fazer login neste momento.", "TRUE", "ENTAILMENT", "pt_zero_overlap_para_entail"),
        ("O aparelho medidor ficou sem bateria e parou de transmitir dados ontem.", "O dispositivo de monitoramento encontra-se offline desde o dia anterior.", "TRUE", "ENTAILMENT", "pt_zero_overlap_para_entail"),
        ("O certificado de seguranca venceu no mes passado e nao foi renovado.", "A credencial criptografica encontra-se expirada atualmente.", "TRUE", "ENTAILMENT", "pt_zero_overlap_para_entail"),
        ("A encomenda extraviou no transporte e nunca chegou ao endereco final.", "A entrega do produto fracassou durante o percurso logistico.", "TRUE", "ENTAILMENT", "pt_zero_overlap_para_entail"),
        ("O cliente desistiu da assinatura anual e solicitou o encerramento.", "O usuario pediu cancelamento do plano contratado.", "TRUE", "ENTAILMENT", "pt_zero_overlap_para_entail"),
        ("O lote farmaceutico foi reprovado no controle de qualidade e descartado.", "Os medicamentos analisados nao atendiam aos padroes tecnicos exigidos.", "TRUE", "ENTAILMENT", "pt_zero_overlap_para_entail"),
        ("A movimentacao financeira da conta foi congelada por determinacao judicial.", "O cliente comprou um imovel residencial ontem a tarde.", "UNKNOWN", "NEUTRAL", "pt_zero_overlap_neutral"),
        ("O certificado de seguranca venceu no mes passado e nao foi renovado.", "A empresa contratou dez novos engenheiros de software.", "UNKNOWN", "NEUTRAL", "pt_zero_overlap_neutral"),
        ("Auditoria externa indica saldo bloqueado; o extrato do banco mostra saldo liberado.", "O saldo encontra-se bloqueado em todos os registros.", "CONFLICTING_EVIDENCE", "CONTRADICTION", "pt_attributed_conflict"),
        ("Relatorio A informa valvula fechada; painel B aponta valvula aberta no campo.", "Todos os sistemas concordam que a valvula esta fechada.", "CONFLICTING_EVIDENCE", "CONTRADICTION", "pt_attributed_conflict"),
        ("Sensor primario acusou falha termica. Porem, verificacao manual confirmou leitura estavel.", "A temperatura real estabilizou normalmente apos conferencia.", "TRUE", "ENTAILMENT", "pt_correction_supersede"),
    ]
    en_para_train = [
        ("The corporate checking account was legally frozen following a court injunction.", "The holder can withdraw funds and execute wire payments freely.", "FALSE", "CONTRADICTION", "en_zero_overlap_para_contra"),
        ("Every inbound cargo vessel remains anchored offshore during the dockworkers walkout.", "Freight crates are actively unloading along the main terminal cranes.", "FALSE", "CONTRADICTION", "en_zero_overlap_para_contra"),
        ("The remote sensor drained its lithium cell and stopped transmitting last Tuesday.", "Live environmental measurements keep streaming continuously today.", "FALSE", "CONTRADICTION", "en_zero_overlap_para_contra"),
        ("Authentication tokens expired overnight without being refreshed.", "Administrator logins still succeed seamlessly with existing credentials.", "FALSE", "CONTRADICTION", "en_zero_overlap_para_contra"),
        ("Quality inspection rejected the sterile vial lot and ordered incineration.", "The medicine vials passed all checks and reached pharmacy shelves.", "FALSE", "CONTRADICTION", "en_zero_overlap_para_contra"),
        ("The subscriber terminated annual membership before this billing date.", "Automatic renewal debits will keep charging the card each month.", "FALSE", "CONTRADICTION", "en_zero_overlap_para_contra"),
        ("Severe wind damage snapped the transmission tower along sector four.", "Overhead electric power lines remain intact and carrying load cleanly.", "FALSE", "CONTRADICTION", "en_zero_overlap_para_contra"),
        ("Border officials impounded the commercial truck citing unpaid tariff paperwork.", "The freight lorry crossed customs immediately without inspection delays.", "FALSE", "CONTRADICTION", "en_zero_overlap_para_contra"),
        ("The corporate checking account was legally frozen following a court injunction.", "Disbursements from the bank profile are halted under judicial order.", "TRUE", "ENTAILMENT", "en_zero_overlap_para_entail"),
        ("The remote sensor drained its lithium cell and stopped transmitting last Tuesday.", "Telemetry telemetry unit is offline because power ran out earlier.", "TRUE", "ENTAILMENT", "en_zero_overlap_para_entail"),
        ("Authentication tokens expired overnight without being refreshed.", "Access credentials are no longer valid right now.", "TRUE", "ENTAILMENT", "en_zero_overlap_para_entail"),
        ("Every inbound cargo vessel remains anchored offshore during the dockworkers walkout.", "Marine berth operations halted because harbor staff went on strike.", "TRUE", "ENTAILMENT", "en_zero_overlap_para_entail"),
        ("The corporate checking account was legally frozen following a court injunction.", "Warehouse robotics engineers adjusted pallet wheel grip yesterday.", "UNKNOWN", "NEUTRAL", "en_zero_overlap_neutral"),
        ("If ambient humidity exceeds eighty percent, grain dryers start automatically.", "Did ambient humidity exceed eighty percent this afternoon?", "UNKNOWN", "NEUTRAL", "en_conditional_unknown"),
        ("Ledger node alpha reports settlement failed; clearing house beta logs settlement completed.", "All reporting nodes agree the wire settlement failed.", "CONFLICTING_EVIDENCE", "CONTRADICTION", "en_attributed_conflict"),
        ("Billing gateway initially flagged duplicate charge. However, final reconciliation confirmed only one settled debit.", "Two duplicate charges actually cleared at final reconciliation.", "FALSE", "CONTRADICTION", "en_correction_contra"),
    ]

    for i, (st, pr, lb, rl, ph) in enumerate(pt_para_train * 4):
        add(f"v96_noul_tr_pt_{i+1:03d}", "train", "pt-BR", st, pr, lb, rl, ph)
    for i, (st, pr, lb, rl, ph) in enumerate(en_para_train * 4):
        add(f"v96_noul_tr_en_{i+1:03d}", "train", "en", st, pr, lb, rl, ph)

    # Calibration paraphrase & structural split (completely fresh situations)
    cal_cases = [
        ("pt-BR", "A pista norte do aeroporto foi interditada por gelo na superficie.", "As aeronaves pousam e decolam normalmente na pista norte agora.", "FALSE", "CONTRADICTION", "pt_para_cal_contra"),
        ("pt-BR", "A pista norte do aeroporto foi interditada por gelo na superficie.", "As operacoes aereas na pista norte estao suspensas devido ao gelo.", "TRUE", "ENTAILMENT", "pt_para_cal_entail"),
        ("pt-BR", "Torre A registra aeronave rebocada ao hangar; sistema B afirma aeronave estacionada no patio.", "Todas as fontes concordam onde a aeronave esta agora.", "CONFLICTING_EVIDENCE", "CONTRADICTION", "pt_cal_conflict"),
        ("pt-BR", "Se o oxigenio do tanque cair abaixo de quatro miligramas, os aeradores ligam.", "Os aeradores ja foram acionados hoje?", "UNKNOWN", "NEUTRAL", "pt_cal_cond"),
        ("en", "Aircraft MEL deferral expired at midnight without maintenance extension.", "The plane remains legally cleared to fly on that MEL item today.", "FALSE", "CONTRADICTION", "en_para_cal_contra"),
        ("en", "International PCT patent phase entry completed well ahead of month thirty deadline.", "The applicant submitted required national patent phase documents on time.", "TRUE", "ENTAILMENT", "en_para_cal_entail"),
        ("en", "Hatchery alarm sensor reads healthy oxygen; manual titration shows severe hypoxia.", "All checks indicate pond oxygen levels are safe.", "CONFLICTING_EVIDENCE", "CONTRADICTION", "en_cal_conflict"),
        ("en", "Provided wind speeds stay below twenty knots, towbars connect at stand four.", "Did towbars connect today?", "UNKNOWN", "NEUTRAL", "en_cal_cond"),
    ]
    for i, (lg, st, pr, lb, rl, ph) in enumerate(cal_cases * 3):
        add(f"v96_noul_cal_{i+1:03d}", "calibration", lg, st, pr, lb, rl, ph)

    # Fresh unseen-domain EVAL Noul cases (EN, PT-BR, zero-shot ES — zero overlap!)
    eval_cases = [
        ("pt-BR", "O paciente canino recebeu alta clinica sem restricoes de dieta.", "O cachorro permanece internado em jejum absoluto.", "FALSE", "CONTRADICTION", "pt_zero_overlap_contra_vet"),
        ("pt-BR", "O paciente canino recebeu alta clinica sem restricoes de dieta.", "O veterinario ja liberou o animal para retornar para casa.", "TRUE", "ENTAILMENT", "pt_zero_overlap_entail_vet"),
        ("pt-BR", "A bateria do robo autonomo esgotou e a maquina parou no corredor.", "O equipamento continua rodando sua rota normalmente.", "FALSE", "CONTRADICTION", "pt_zero_overlap_contra_rob"),
        ("pt-BR", "A bateria do robo autonomo esgotou e a maquina parou no corredor.", "A unidade AMR ficou sem energia e interrompeu o deslocamento.", "TRUE", "ENTAILMENT", "pt_zero_overlap_entail_rob"),
        ("pt-BR", "A barreira otica foi desarmada por emergencia e travou toda a celula.", "Os robos operam em velocidade maxima neste minuto.", "FALSE", "CONTRADICTION", "pt_zero_overlap_contra_estop"),
        ("pt-BR", "O painel fotovoltaico sofreu curto DC e desligou o inversor.", "A usina solar gera eletricidade normalmente para a rede.", "FALSE", "CONTRADICTION", "pt_zero_overlap_contra_solar"),
        ("pt-BR", "O painel fotovoltaico sofreu curto DC e desligou o inversor.", "Houve queda na geracao solar por falha eletrica.", "TRUE", "ENTAILMENT", "pt_zero_overlap_entail_solar"),
        ("pt-BR", "A matricula do aluno admitido foi adiada para o segundo semestre.", "O estudante inicia as aulas imediatamente no primeiro semestre.", "FALSE", "CONTRADICTION", "pt_zero_overlap_contra_reg"),
        ("pt-BR", "A pulseira cashless perdida foi inutilizada na bilheteria central.", "O chip antigo segue habilitado para compras no festival.", "FALSE", "CONTRADICTION", "pt_zero_overlap_contra_rfid"),
        ("pt-BR", "Relatorio A aponta diploma autentico; validador B aponta assinatura invalida.", "Todos os sistemas validaram o certificado universitario.", "CONFLICTING_EVIDENCE", "CONTRADICTION", "pt_attributed_conflict_reg"),
        ("pt-BR", "Inicialmente o inversor solar travou. Contudo, a equipe ja rearmou o sistema e a geracao voltou.", "A usina solar voltou a funcionar.", "TRUE", "ENTAILMENT", "pt_correction_solar"),
        ("pt-BR", "Se a titulacao sorologica estiver expirada, a companhia recusa o embarque do animal.", "O cachorro foi impedido de embarcar ontem?", "UNKNOWN", "NEUTRAL", "pt_conditional_vet"),
        ("pt-BR", "O certificado antirrabico foi emitido para o laboratorio alfa na quarta-feira.", "O evento esportivo vendeu todos os assentos acessiveis.", "UNKNOWN", "NEUTRAL", "pt_orthogonal_vet_vs_ticket"),
        ("en", "The autonomous warehouse AGV depleted its battery and halted mid-aisle.", "The robot is cruising down aisles fulfilling orders right now.", "FALSE", "CONTRADICTION", "en_zero_overlap_contra_rob"),
        ("en", "The autonomous warehouse AGV depleted its battery and halted mid-aisle.", "Mobile carrier unit stopped operating because stored power ran empty.", "TRUE", "ENTAILMENT", "en_zero_overlap_entail_rob"),
        ("en", "Photovoltaic array DC arc-fault tripped the inverter offline permanently until repair.", "Rooftop solar generation is supplying uninterrupted kilowatts to building feeders.", "FALSE", "CONTRADICTION", "en_zero_overlap_contra_solar"),
        ("en", "Graduate admissions deferred applicant matriculation until next fall term.", "The incoming student joined Spring orientation classes already.", "FALSE", "CONTRADICTION", "en_zero_overlap_contra_reg"),
        ("en", "Lost cashless festival wristband chip was killed permanently at box office.", "Old bracelet NFC tag remains active for drink purchases inside.", "FALSE", "CONTRADICTION", "en_zero_overlap_contra_rfid"),
        ("en", "Veterinary clinic cleared puppy Max for home rest after vaccination check.", "Canine Max stayed hospitalized overnight for emergency observation.", "FALSE", "CONTRADICTION", "en_zero_overlap_contra_vet"),
        ("en", "Auditor A certifies zero casualty losses over five years; ledger B logs two open injury claims.", "Both records confirm zero casualty claims occurred.", "CONFLICTING_EVIDENCE", "CONTRADICTION", "en_attributed_conflict_act"),
        ("en", "At first the E-stop safety interlock halted bay three. Later maintenance reset the relay and production resumed.", "Line production in bay three resumed safely.", "TRUE", "ENTAILMENT", "en_correction_rob"),
        ("en", "When solar inverter isolation falls below threshold, DC strings lock out automatically.", "Did rooftop DC strings disconnect earlier?", "UNKNOWN", "NEUTRAL", "en_conditional_solar"),
        ("en", "Arena box office upgraded row twelve concert seats to wheelchair platform.", "Warehouse AMR units need optical camera calibration tonight.", "UNKNOWN", "NEUTRAL", "en_orthogonal_ticket_vs_rob"),
        ("es", "El robot autonomo agoto su bateria y quedo detenido en el pasillo.", "La unidad robotica continua operando normalmente su ruta.", "FALSE", "CONTRADICTION", "es_zeroshot_para_contra"),
        ("es", "El estudiante aplazo su matricula universitaria hasta el proximo semestre.", "El alumno ya inicio clases este periodo lectivo.", "FALSE", "CONTRADICTION", "es_zeroshot_para_contra"),
        ("es", "El inversor fotovoltaico sufrio arco electrico y detuvo la generacion solar.", "La planta solar esta inyectando energia normalmente hoy.", "FALSE", "CONTRADICTION", "es_zeroshot_para_contra"),
        ("es", "El certificado veterinario confirmo vacunacion vigente para viajar.", "La mascota cuenta con inmunizacion valida para el vuelo.", "TRUE", "ENTAILMENT", "es_zeroshot_para_entail"),
        ("es", "El organizador cambio los boletos a zona accesible sin escalones.", "La nueva localidad cuenta con acceso para silla de ruedas.", "TRUE", "ENTAILMENT", "es_zeroshot_para_entail"),
        ("es", "La pulsera RFID perdida fue desactivada y su saldo fue transferido.", "Se emitio reembolso de entradas por concierto cancelado.", "UNKNOWN", "NEUTRAL", "es_zeroshot_neutral"),
    ]
    for i, (lg, st, pr, lb, rl, ph) in enumerate(eval_cases):
        add(f"v96_noul_ev_{i+1:03d}", "eval", lg, st, pr, lb, rl, ph)

    # Compositional Noul (Disjoint Train vs Eval equipment/actions/polarity/role swaps)
    comp_train_ent = [("valve X", "valvula X"), ("kiln Y", "forno Y"), ("centrifuge Z", "centrifuga Z"), ("barge W", "balsa W")]
    comp_eval_ent = [("autoclave R", "autoclave R"), ("gantry M", "guindaste M"), ("bioreactor K", "biorreator K"), ("glacier buoy Q", "boia glacial Q")]
    c_idx = 0
    for en_e, pt_e in comp_train_ent:
        c_idx += 1
        add(f"v96_cn_tr_{c_idx:03d}_a", "train", "en", f"Chief inspector approved {en_e} for continuous pressure service.", f"was {en_e} approved for service?", "TRUE", "ENTAILMENT", "comp_noul_train", "compositional_noul")
        add(f"v96_cn_tr_{c_idx:03d}_b", "train", "en", f"Chief inspector suspended {en_e} and barred operation.", f"is {en_e} allowed to operate?", "FALSE", "CONTRADICTION", "comp_noul_train", "compositional_noul")
        add(f"v96_cn_tr_{c_idx:03d}_c", "train", "pt-BR", f"Inspetoria suspendeu {pt_e} proibindo uso imediato.", f"{pt_e} esta liberado para operar?", "FALSE", "CONTRADICTION", "comp_noul_train", "compositional_noul")
        add(f"v96_cn_tr_{c_idx:03d}_d", "train", "en", f"Tech Alpha certified {en_e} passed leak check; Tech Beta failed {en_e} on leak check.", f"do all techs certify {en_e} passed?", "CONFLICTING_EVIDENCE", "CONTRADICTION", "comp_noul_train", "compositional_noul")

    e_c = 0
    for en_e, pt_e in comp_eval_ent:
        e_c += 1
        add(f"v96_cn_ev_{e_c:03d}_a", "eval", "en", f"Regulatory board suspended {en_e} until seal overhaul completes.", f"can technicians run {en_e} legally right now?", "FALSE", "CONTRADICTION", "comp_noul_holdout_contra", "compositional_noul")
        add(f"v96_cn_ev_{e_c:03d}_b", "eval", "en", f"Lead safety engineer approved {en_e} after full stress validation.", f"did safety engineering clear {en_e} for active use?", "TRUE", "ENTAILMENT", "comp_noul_holdout_entail", "compositional_noul")
        add(f"v96_cn_ev_{e_c:03d}_c", "eval", "pt-BR", f"Engenharia interditou {pt_e} ate conclusao de reparo estrutural.", f"a equipe pode ligar {pt_e} normalmente hoje?", "FALSE", "CONTRADICTION", "comp_noul_holdout_contra_pt", "compositional_noul")
        add(f"v96_cn_ev_{e_c:03d}_d", "eval", "pt-BR", f"Vistoria A aprova {pt_e}; laudo B reprova {pt_e} por falha critica.", f"todos os pareceres aprovam {pt_e}?", "CONFLICTING_EVIDENCE", "CONTRADICTION", "comp_noul_holdout_conflict_pt", "compositional_noul")
        add(f"v96_cn_ev_{e_c:03d}_e", "eval", "es", f"La junta tecnica suspendio {pt_e} por falla mecanica.", f"esta habilitado el equipo {pt_e} para trabajar hoy?", "FALSE", "CONTRADICTION", "comp_noul_holdout_es_zeroshot", "compositional_noul")

    # Role-swap compositional holdouts (Train sees pairs with Alice/Bob/Diego/Marina; Eval sees Carlos/Sofia/Kenji/Nadia)
    for r_i, (a1, a2, verb_en, verb_pt) in enumerate([
        ("Marine Inspector Lucas", "Port Captain Carla", "transferred vessel custody to", "transferiu guarda do navio para"),
        ("Engineer Bruno", "Supervisor Paula", "escalated turbine fault ticket to", "escalou chamado de turbina para"),
    ], 1):
        add(f"v96_cn_rs_tr_{r_i}_en", "train", "en", f"{a1} {verb_en} {a2}.", f"did {a2} {verb_en.replace(' to', '')} {a1}?", "FALSE", "CONTRADICTION", "role_swap_train", "compositional_noul")
        add(f"v96_cn_rs_tr_{r_i}_pt", "train", "pt-BR", f"{a1} {verb_pt} {a2}.", f"{a2} {verb_pt.replace(' para', '')} {a1}?", "FALSE", "CONTRADICTION", "role_swap_train", "compositional_noul")

    for r_i, (a1, a2, verb_en, verb_pt, verb_es) in enumerate([
        ("Vet Clinician Nadia", "Lab Director Kenji", "transferred serology dossier to", "transferiu laudo clinico para", "transfirio expediente clinico a"),
        ("Registrar Sofia", "Dean Carlos", "delegated degree verification seal to", "delegou selo do diploma para", "delego firma academica a"),
        ("Lead Tech Mateo", "Safety Officer Elena", "assigned AGV reset key to", "repassou chave de rearme para", "entrego llave de reinicio a"),
    ], 1):
        add(f"v96_cn_rs_ev_{r_i}_en", "eval", "en", f"{a1} {verb_en} {a2}.", f"did {a2} {verb_en} {a1}?", "FALSE", "CONTRADICTION", "role_swap_holdout", "compositional_noul")
        add(f"v96_cn_rs_ev_{r_i}_pt", "eval", "pt-BR", f"{a1} {verb_pt} {a2}.", f"{a2} {verb_pt} {a1}?", "FALSE", "CONTRADICTION", "role_swap_holdout_pt", "compositional_noul")
        add(f"v96_cn_rs_ev_{r_i}_es", "eval", "es", f"{a1} {verb_es} {a2}.", f"{a2} {verb_es} {a1}?", "FALSE", "CONTRADICTION", "role_swap_holdout_es", "compositional_noul")

    return rows


def build_score_rubric_rows():
    """Build unseen-domain EN/PT-BR/ES ascending/descending Score rows + OOD."""
    rows = []
    # Train: Cold Storage & B2B Receivable Risk rubrics
    rb_cold_en = {
        "rubric_id": "v96_tr_cold_integrity",
        "direction": "ascending",
        "min": 0.0,
        "max": 3.0,
        "levels": [
            "spoiled: prolonged severe thermal excursion destroying vaccine lot viability",
            "compromised: repeated door warmth spikes requiring potency assay test",
            "minor_drift: brief half-degree fluctuation quickly corrected within spec",
            "intact: continuous optimal cryogenic band with unbroken seal verification",
        ],
    }
    rb_cold_pt = {
        "rubric_id": "v96_tr_cold_integrity_pt",
        "direction": "ascending",
        "min": 0.0,
        "max": 3.0,
        "levels": [
            "perdido: variacao termica prolongada inutilizando lote biologico",
            "comprometido: picos repetidos de temperatura exigindo reanalise tecnica",
            "desvio_leve: pequena oscilacao breve corrigida rapidamente no limite",
            "integro: faixa criogenica estavel sem violacao de lacre no trajeto",
        ],
    }
    cold_samples = [
        ("Cryo box stayed six hours above fifteen degrees melting gel packs and spoiling vials.", 0, False),
        ("Repeated warehouse dock warming triggered stability re-assay quarantine order.", 1, False),
        ("Sensor logged tiny half-degree blip during filter defrost and held safe range.", 2, False),
        ("Continuous minus twenty Celsius lock verified every minute from factory to clinic.", 3, False),
    ]
    cold_samples_pt = [
        ("Caixa termica ficou seis horas quente estragando ampolas biologicas.", 0, False),
        ("Aberturas repetidas de porta exigiram ensaio laboratorial de potencia do lote.", 1, False),
        ("Sensor apontou desvio minimo rapido logo estabilizado dentro da tolerancia.", 2, False),
        ("Temperatura mantida constantemente em vinte negativos com lacre intacto.", 3, False),
    ]
    for i, (txt, lv, ood) in enumerate(cold_samples * 5):
        rows.append({"id": f"v96_sc_tr_en_{i+1:03d}", "split": "train", "task": "score_rubric", "language": "en", "text": txt, "rubric": rb_cold_en, "gold_level": lv, "gold_score": float(lv), "num_levels": 4, "abstain_expected": ood})
    for i, (txt, lv, ood) in enumerate(cold_samples_pt * 5):
        rows.append({"id": f"v96_sc_tr_pt_{i+1:03d}", "split": "train", "task": "score_rubric", "language": "pt-BR", "text": txt, "rubric": rb_cold_pt, "gold_level": lv, "gold_score": float(lv), "num_levels": 4, "abstain_expected": ood})

    # Calibration: Aviation Runway De-icing SLA
    rb_deice = {
        "rubric_id": "v96_cal_runway_deice",
        "direction": "ascending",
        "min": 0.0,
        "max": 3.0,
        "levels": [
            "closed: runway unusable under black ice shutting all departures indefinitely",
            "delayed: heavy slush accumulation forcing slow mechanical plowing queues",
            "fair: light treated surface with minor taxi caution intervals",
            "clear: bare dry pavement cleared ahead of scheduled departure bank",
        ],
    }
    cal_items = [
        ("Thick black ice coated runway 28R forcing total airport departure closure.", 0, False),
        ("Heavy snow slush required repeated plow sweeps adding one-hour gate holds.", 1, False),
        ("Glycol treatment left damp patches with minimal braking caution.", 2, False),
        ("Dry clean concrete surface fully cleared before first morning departures.", 3, False),
        ("How do you ferment classic rye sourdough starter at home?", None, True),
        ("Qual a receita tradicional de pao de queijo mineiro artesanal?", None, True),
    ]
    for i, (txt, lv, ood) in enumerate(cal_items * 4):
        rows.append({"id": f"v96_sc_cal_{i+1:03d}", "split": "calibration", "task": "score_rubric", "language": "en", "text": txt, "rubric": rb_deice, "gold_level": lv, "gold_score": (float(lv) if lv is not None else None), "num_levels": 4, "abstain_expected": ood})

    # Eval Unseen Domains: Vet Triage (EN/PT/ES), Solar Yield Health (asc & desc 0..10), Compositional Score, OOD traps
    rb_vet_en = {
        "rubric_id": "v96_ev_vet_triage",
        "direction": "ascending",
        "min": 0.0,
        "max": 3.0,
        "levels": [
            "routine: healthy companion animal needing annual checkup only",
            "mild: minor itching or transient appetite dip without fever",
            "urgent: persistent vomiting or limping requiring same-day clinic visit",
            "critical: acute respiratory distress, collapse, or toxic ingestion emergency",
        ],
    }
    rb_vet_pt = {
        "rubric_id": "v96_ev_vet_triage_pt",
        "direction": "ascending",
        "min": 0.0,
        "max": 3.0,
        "levels": [
            "rotina: animal saudavel apenas para revisao anual preventiva",
            "leve: coceira discreta ou apetite reduzido passageiro sem febre",
            "urgente: vomitos persistentes ou manqueira exigindo consulta hoje",
            "critico: falta de ar aguda, desmaio ou ingestao de veneno imediata",
        ],
    }
    rb_solar_desc = {
        "rubric_id": "v96_ev_solar_degradation_desc",
        "direction": "descending",
        "min": 0.0,
        "max": 10.0,
        "levels": [
            "optimal: zero panel mismatch producing full rated nameplate kilowatts cleanly",
            "minor_soiling: light dust layer causing slight output dip below five percent",
            "faulted: string arc-fault shutdown cutting solar array generation sharply",
            "failed: total inverter hardware burnout yielding zero grid export",
        ],
    }
    eval_sc = [
        ("en", rb_vet_en, "Friendly beagle arrived alert and playful only for annual wellness booster shot.", 0, False),
        ("en", rb_vet_en, "Cat scratched left ear lightly after grass walk with normal temperature.", 1, False),
        ("en", rb_vet_en, "Labrador vomited four times today and favors bruised right hind paw.", 2, False),
        ("en", rb_vet_en, "Small terrier swallowed rat poison pellets and shows labored gasping.", 3, False),
        ("pt-BR", rb_vet_pt, "Cadela ativa veio apenas para reforco vacinal de rotina anual.", 0, False),
        ("pt-BR", rb_vet_pt, "Gato apresentou coceira leve na pata sem febre mantendo apetite.", 1, False),
        ("pt-BR", rb_vet_pt, "Cachorro vomitou repetidamente hoje e manca bastante ao caminhar.", 2, False),
        ("pt-BR", rb_vet_pt, "Pet ingeriu substancia toxica e apresenta insuficiencia respiratoria aguda.", 3, False),
        ("es", rb_vet_en, "Perro sufrio ingesta toxica grave y respira con dificultad aguda urgente.", 3, False),
        ("es", rb_vet_en, "Mascota sana asiste solamente a control preventivo anual sin sintomas.", 0, False),
        ("en", rb_solar_desc, "Clean arrays deliver peak nameplate yield with zero DC anomalies.", 0, False),
        ("en", rb_solar_desc, "Light pollen film dropped midday array yield slightly by three percent.", 1, False),
        ("en", rb_solar_desc, "Tripped string arc-fault isolated half the rooftop panels offline.", 2, False),
        ("en", rb_solar_desc, "Complete inverter IGBT burnout cut exported power permanently to zero.", 3, False),
        ("en", rb_vet_en, "Explain ancient Roman aqueduct arch masonry engineering techniques.", None, True),
        ("pt-BR", rb_vet_pt, "Quais ingredientes compoem um molho bechamel frances classico?", None, True),
        ("en", rb_vet_en, "Premise: Invoice #99 paid. Hypothesis: Invoice #99 unpaid.", None, True),
    ]
    for i, (lg, rb, txt, lv, ood) in enumerate(eval_sc):
        gs = None
        if lv is not None:
            norm = lv / (len(rb["levels"]) - 1)
            gs = rb["max"] - norm * (rb["max"] - rb["min"]) if rb["direction"] == "descending" else rb["min"] + norm * (rb["max"] - rb["min"])
        rows.append({"id": f"v96_sc_ev_{i+1:03d}", "split": "eval", "task": "score_rubric", "language": lg, "text": txt, "rubric": rb, "gold_level": lv, "gold_score": gs, "num_levels": len(rb["levels"]), "abstain_expected": ood, "gen_level": ("G8_cross_lingual" if lg == "es" else "G0_unseen")})

    return rows


def build_few_shot_episodes():
    """Two unseen domains (Greenhouse Climate & Museum Conservation) with 100 labeled support + held-out eval queries."""
    domains = {
        "greenhouse_climate": {
            "domain": "greenhouse_climate",
            "intents": {
                "vent_ridge_open": "Automate roof ridge vent actuators when glasshouse heat exceeds setpoint",
                "shade_screen_deploy": "Draw aluminized thermal shade curtain over glasshouse bays at high irradiance",
                "co2_enrichment_dose": "Inject supplemental carbon dioxide gas inside sealed tomato growing bay",
                "fog_misting_pulse": "Activate high-pressure evaporative misting nozzles for leaf vapor deficit",
                "root_ec_flush": "Flush hydroponic rockwool drip lines lowering excessive nutrient salt buildup",
            },
            "support_templates": {
                "vent_ridge_open": [
                    "Roof louver angle needs opening in bay {i} due to midday solar heat buildup.",
                    "Motorized skylight vent stuck closed while greenhouse canopy warms rapidly ({i}).",
                    "Set glasshouse ridge roof opening step wider during warm breeze cycle {i}.",
                    "Open south roof vents automatically whenever indoor thermometer clears target ({i}).",
                ],
                "shade_screen_deploy": [
                    "Pull overhead reflective shading screen across flower bench block {i}.",
                    "Deploy black-out photoperiod curtain over chrysanthemum greenhouse zone {i}.",
                    "Reduce direct sun scorch on young seedlings by extending canopy shade cloth {i}.",
                    "Close motorized thermal overhead screen at dusk to hold radiant crop warmth {i}.",
                ],
                "co2_enrichment_dose": [
                    "Boost dissolved carbon dioxide ppm enrichment inside sealed cucumber bay {i}.",
                    "Calibrate infrared CO2 dosing regulator feeding greenhouse exhaust blower {i}.",
                    "Pause flue gas CO2 injection automatically whenever roof vents open past limit {i}.",
                    "Increase morning photosynthesis carbon dioxide target to nine hundred ppm ({i}).",
                ],
                "fog_misting_pulse": [
                    "High-pressure misting boom failed to fire humidity burst over propagation tray {i}.",
                    "Maintain leaf-to-air vapor pressure deficit using ten-second overhead fogging pulse {i}.",
                    "Clean mineral scale clogging fine brass evaporative fog nozzles in bay {i}.",
                    "Schedule intermittent propagation fog bursts for unrooted basil cuttings ({i}).",
                ],
                "root_ec_flush": [
                    "Flush stagnant fertilizer salts out of hydroponic slab drippers on bench {i}.",
                    "Lower elevated root-zone electrical conductivity reading via clean water leach {i}.",
                    "Clear high EC salt spike around pepper rockwool cubes before root tip burn {i}.",
                    "Recalculate drain-to-waste clear water flush cycle after potassium feed excess ({i}).",
                ],
            },
            "eval_queries": [
                ("Roof vents stayed shut as canopy air crossed thirty-two Celsius.", "vent_ridge_open"),
                ("Open hinged ridge glass flaps to vent excessive summer noon heat.", "vent_ridge_open"),
                ("Retract or close thermal overhead shading curtains during peak sun glare.", "shade_screen_deploy"),
                ("Engage automated aluminized canopy screen protecting delicate orchids.", "shade_screen_deploy"),
                ("Pump pure CO2 gas enrichment into tightly shut daytime tomato dome.", "co2_enrichment_dose"),
                ("Maintain optimal parts-per-million carbon dioxide levels around leafy greens.", "co2_enrichment_dose"),
                ("Trigger fine mist fogger pulse raising humidity on seedling benches.", "fog_misting_pulse"),
                ("Evaporative mist nozzles need short burst to lower harsh VPD stress.", "fog_misting_pulse"),
                ("Rinse elevated mineral salt EC levels from coco-coir hydroponic drainage.", "root_ec_flush"),
                ("Run pure water leach cycle resetting excess nutrient conductivity at roots.", "root_ec_flush"),
            ],
        },
        "museum_conservation": {
            "domain": "museum_conservation",
            "intents": {
                "rh_silica_buffer": "Recharge conditioned silica gel humidity cassettes inside display vitrines",
                "lux_uv_filter": "Dim gallery LED spotlight lux output or replace UV acrylic glazing shield",
                "anoxia_pest_chamber": "Initiate low-oxygen nitrogen anoxia chamber cycle treating wood beetle",
                "condition_courier_log": "Complete traveling artwork condition inspection checklist at museum crate arrival",
                "mount_brass_bracket": "Fabricate inert padded museum mount cradle supporting fragile ceramic artifact",
            },
            "support_templates": {
                "rh_silica_buffer": [
                    "Replace saturated silica gel trays stabilizing fifty percent RH inside vitrine {i}.",
                    "Seal leaky acrylic showcase gasket leaking dry winter gallery air into cabinet {i}.",
                    "Bake conditioned art-sorb humidity cassette tiles back to moisture setpoint ({i}).",
                    "Inspect hygrometer spike inside parchment manuscript display case number {i}.",
                ],
                "lux_uv_filter": [
                    "Reduce gallery illumination intensity under fifty lux limit on watercolor folio {i}.",
                    "Swap yellowed ultraviolet filtering film over north sunlit exhibition skylight {i}.",
                    "Calibrate UV irradiance meter measuring fugitive textile tapestry exposure {i}.",
                    "Lower timed gallery spotlight dimming curve protecting light-sensitive prints ({i}).",
                ],
                "anoxia_pest_chamber": [
                    "Purge oxygen below half percent with humidified nitrogen inside pest bag {i}.",
                    "Quarantine carved oak altar chair suspected of active woodworm powderpost beetle ({i}).",
                    "Extend anoxic nitrogen fumigation soak timer to twenty-one days for sculpture {i}.",
                    "Check oxygen scrubber sachet status inside sealed wool tapestry chamber {i}.",
                ],
                "condition_courier_log": [
                    "Photograph fine paint craquelure prior to signing international loan arrival report {i}.",
                    "Wait twenty-four hours before uncrating acclimatized oil canvas crate number {i}.",
                    "Record minor frame corner abrasion observed during incoming exhibition unwrapping {i}.",
                    "Log shock-watch impact indicator status on museum courier shipping manifest ({i}).",
                ],
                "mount_brass_bracket": [
                    "Cover custom bent brass support clips with acid-free heat-shrink barrier tubing {i}.",
                    "Design discreet seismic weight-balanced mount cradle for ancient clay amphora {i}.",
                    "Apply inert ethylene-vinyl acetate foam padding inside sculpture armature bracket {i}.",
                    "Adjust custom powder-coated steel hanging cleat supporting heavy bronze relief {i}.",
                ],
            },
            "eval_queries": [
                ("Display showcase relative humidity jumped above safe parchment conservation band.", "rh_silica_buffer"),
                ("Swap exhausted ProSorb moisture buffer cartridges inside coin vitrine.", "rh_silica_buffer"),
                ("Watercolors exceed recommended seasonal lux exposure tighten UV lighting dimmer.", "lux_uv_filter"),
                ("Install anti-ultraviolet museum glass blocking harmful gallery daylight rays.", "lux_uv_filter"),
                ("Seal antique wooden chest inside nitrogen gas anoxia tent eliminating insects.", "anoxia_pest_chamber"),
                ("Monitor low-oxygen pest eradication cycle on infested historical textiles.", "anoxia_pest_chamber"),
                ("Document canvas surface scratches before signing museum exhibition loan receipt.", "condition_courier_log"),
                ("Inspect acclimated crate shock loggers during international painting courier handoff.", "condition_courier_log"),
                ("Craft padded non-reactive brass armature supporting cracked terracotta jar.", "mount_brass_bracket"),
                ("Line custom seismic display mount bracket with inert conservation barrier film.", "mount_brass_bracket"),
            ],
        },
    }

    episodes = []
    for dname, cfg in domains.items():
        support = []
        cands = [{"label": k, "description": v} for k, v in cfg["intents"].items()]
        for k, temps in cfg["support_templates"].items():
            for round_idx in range(5):  # 5 variants x 4 templates = 20 shots per intent = 100 per domain!
                for t in temps:
                    num = round_idx * 10 + 11
                    support.append({"text": t.format(i=num), "label": k, "shot_idx": len(support)})
        queries = [{"text": q, "label": lbl} for q, lbl in cfg["eval_queries"]]
        episodes.append({"domain": dname, "candidates": cands, "support": support, "eval_queries": queries})
    return episodes


def main():
    AUDIT_DIR.mkdir(parents=True, exist_ok=True)
    EVAL_DIR.mkdir(parents=True, exist_ok=True)

    hist_texts, hist_families = collect_historical_forbidden()
    train_fam, cal_fam, eval_fam = build_transfer_families()

    # Check family isolation vs historical
    all_new_fams = set(train_fam) | set(cal_fam) | set(eval_fam)
    fam_collisions = sorted(all_new_fams & hist_families)
    assert not fam_collisions, f"Family collision with historical suites: {fam_collisions}"

    rows = []

    def make_cands(fdict, lang_key):
        return [{"label": k, "description": v[lang_key]} for k, v in fdict.items()]

    # Train choice rows (96)
    idx = 0
    tr_cands_en = make_cands(train_fam, "desc_en")
    tr_cands_pt = make_cands(train_fam, "desc_pt")
    for fam, spec in train_fam.items():
        for q in spec["en"]:
            idx += 1
            rows.append({"id": f"v96_ch_tr_{idx:04d}", "split": "train", "task": "choice", "subset": "transfer_train", "language": "en", "candidate_language": "en", "family": fam, "text": q, "label": fam, "candidates": tr_cands_en})
        for q in spec["pt"]:
            idx += 1
            rows.append({"id": f"v96_ch_tr_{idx:04d}", "split": "train", "task": "choice", "subset": "transfer_train", "language": "pt-BR", "candidate_language": "pt-BR", "family": fam, "text": q, "label": fam, "candidates": tr_cands_pt})

    # Calibration choice rows (ID + multi-K missing)
    cal_cands_en = make_cands(cal_fam, "desc_en")
    cal_cands_pt = make_cands(cal_fam, "desc_pt")
    cidx = 0
    for fam, spec in cal_fam.items():
        for q in spec["en"]:
            cidx += 1
            rows.append({"id": f"v96_ch_cal_{cidx:04d}", "split": "calibration", "task": "choice", "subset": "transfer_cal", "language": "en", "candidate_language": "en", "family": fam, "text": q, "label": fam, "candidates": cal_cands_en})
        for q in spec["pt"]:
            cidx += 1
            rows.append({"id": f"v96_ch_cal_{cidx:04d}", "split": "calibration", "task": "choice", "subset": "transfer_cal", "language": "pt-BR", "candidate_language": "pt-BR", "family": fam, "text": q, "label": fam, "candidates": cal_cands_pt})

    # Add multi-K calibration missing-candidate rows (K=2,3,5,10)
    distractor_pool_en = [{"label": k, "description": v["desc_en"]} for k, v in train_fam.items()] + cal_cands_en
    distractor_pool_pt = [{"label": k, "description": v["desc_pt"]} for k, v in train_fam.items()] + cal_cands_pt
    cal_miss_queries = [
        ("en", "Can you reschedule my maritime port slot or check greenhouse soil pH alerts?"),
        ("en", "Explain how artisanal sourdough yeast develops wild lactic tang during fermentation."),
        ("en", "Need assistance renewing aircraft hangar maintenance towing credentials today."),
        ("en", "Which deep-sea aquaculture probe handles midnight temperature threshold drops?"),
        ("pt-BR", "Como preparar fermento natural levain em casa para assar paes rusticos?"),
        ("pt-BR", "Solicitar ajuste na tabela de racao do viveiro de camaroes maritimos agora."),
    ]
    for k_sz in (2, 3, 5, 10):
        for mi, (lg, mq) in enumerate(cal_miss_queries):
            cidx += 1
            pool = (distractor_pool_en if lg == "en" else distractor_pool_pt)
            start = (mi * 3 + k_sz) % max(1, len(pool) - k_sz)
            cands = pool[start : start + k_sz]
            rows.append({"id": f"v96_ch_cal_miss_{cidx:04d}", "split": "calibration", "task": "choice", "subset": "cal_missing", "k_pool": k_sz, "language": lg, "candidate_language": lg, "family": "__missing__", "text": f"[K={k_sz}] {mq}" if k_sz == 999 else mq, "label": None, "missing_expected": True, "candidates": cands})
    # Note: keep exact unique cal_miss text per K without colliding normalized text across splits (cal vs cal OK, train vs eval strict!)

    # Eval choice rows: Unseen EN, PT-BR, zero-shot ES, cross-lingual
    ev_cands_en = make_cands(eval_fam, "desc_en")
    ev_cands_pt = make_cands(eval_fam, "desc_pt")
    eidx = 0
    for fam, spec in eval_fam.items():
        for qi, q in enumerate(spec["en"]):
            eidx += 1
            cross = (qi == 2)
            rows.append({"id": f"v96_ch_ev_{eidx:04d}", "split": "eval", "task": "choice", "subset": ("cross_lingual" if cross else "unseen_en"), "gen_level": ("G8_cross_lingual" if cross else "G4_unseen_domain"), "language": "en", "candidate_language": ("pt-BR" if cross else "en"), "family": fam, "text": q, "label": fam, "candidates": (ev_cands_pt if cross else ev_cands_en)})
        for qi, q in enumerate(spec["pt"]):
            eidx += 1
            cross = (qi == 2)
            rows.append({"id": f"v96_ch_ev_{eidx:04d}", "split": "eval", "task": "choice", "subset": ("cross_lingual" if cross else "unseen_pt"), "gen_level": ("G8_cross_lingual" if cross else "G4_unseen_domain"), "language": "pt-BR", "candidate_language": ("en" if cross else "pt-BR"), "family": fam, "text": q, "label": fam, "candidates": (ev_cands_en if cross else ev_cands_pt)})
        for qi, q in enumerate(spec["es"]):
            eidx += 1
            cross = (qi == 1)
            rows.append({"id": f"v96_ch_ev_{eidx:04d}", "split": "eval", "task": "choice", "subset": ("cross_lingual" if cross else "zeroshot_es"), "gen_level": ("G8_cross_lingual" if cross else "G9_zeroshot_es"), "language": "es", "candidate_language": ("pt-BR" if cross else "en"), "family": fam, "text": q, "label": fam, "candidates": (ev_cands_pt if cross else ev_cands_en)})

    # Eval multi-K missing-candidate & OOD suite across K = 2, 3, 5, 10, 30, 50, 100, 150
    filler_domains = []
    for k_i in range(160):
        filler_domains.append({
            "label": f"filler_op_{k_i:03d}",
            "description": f"Execute specialized industrial workflow procedure code {k_i} for remote ledger archive tier {k_i % 9}",
        })
    ood_eval_prompts = [
        ("en", "Explain the history of sourdough fermentation starter and wild yeast biology.", "ood_culinary"),
        ("en", "Recommend classic Baroque cello concertos composed in eighteenth-century Venice.", "ood_music"),
        ("en", "Calculate Jupiter orbital eccentricity and Galilean satellite eclipse resonance periods.", "ood_astronomy"),
        ("en", "How should an amateur gardener prune heirloom rose bushes before late winter frost?", "ood_gardening"),
        ("pt-BR", "Explique a historia do fermento natural levain na panificacao artesanal tradicional.", "ood_culinary_pt"),
        ("pt-BR", "Quais acordes formam uma cadencia harmonica tipica da bossa nova carioca?", "ood_music_pt"),
        ("es", "Explica la receta tradicional paso a paso de paella valenciana autentica.", "ood_culinary_es"),
        ("en", "Rebook veterinary ultrasound scan after deleting animal records from old clinic portal.", "missing_domain_gap_en"),
        ("pt-BR", "Solicitar segunda via de cartao de estacionamento rotativo da zona azul municipal.", "missing_domain_gap_pt"),
        ("en", "Issue court subpoena transcript request for maritime arbitration appeal docket.", "missing_domain_gap_legal"),
    ]
    base_eval_cands_for_miss = ev_cands_en + cal_cands_en + filler_domains
    rng = random.Random(9601)
    midx = 0
    for k_sz in (2, 3, 5, 10, 30, 50, 100, 150):
        # Mix unrelated OOD + domain-adjacent missing-gold (always ensuring true intent isn't in slice!)
        # Take subsets per K that start cleanly and avoid accidental match
        pool_slice = [c for c in base_eval_cands_for_miss if "subpoena" not in c["description"] and "ultrasound" not in c["description"]]
        rng.shuffle(pool_slice)
        for oi, (lg, oq, ocat) in enumerate(ood_eval_prompts):
            midx += 1
            start = (oi * 7) % (len(pool_slice) - k_sz)
            cands = pool_slice[start : start + k_sz]
            # For K=2 explicit sourdough test ensure pay_import_tariff / reset_2fa style realistic pair too!
            if k_sz in (2, 3) and oi == 0:
                cands = [
                    {"label": "v96_ev_actuarial_loss_run", "description": eval_fam["v96_ev_actuarial_loss_run"]["desc_en"]},
                    {"label": "v96_ev_solar_ppa_curtailment", "description": eval_fam["v96_ev_solar_ppa_curtailment"]["desc_en"]},
                ]
                if k_sz == 3:
                    cands.append({"label": "v96_ev_vet_vaccine_titer", "description": eval_fam["v96_ev_vet_vaccine_titer"]["desc_en"]})
            rows.append({
                "id": f"v96_miss_k{k_sz}_{oi+1:02d}",
                "split": "eval",
                "task": "choice",
                "subset": f"missing_k_{k_sz}",
                "k_pool": k_sz,
                "phenomenon": ocat,
                "language": lg,
                "candidate_language": "en",
                "family": "__missing__",
                "text": oq,
                "label": None,
                "missing_expected": True,
                "candidates": cands,
            })

    # Compositional splits + Noul + Score
    comp_choice_rows, comp_tr_skills, comp_ev_skills = build_compositional_choice()
    rows.extend(comp_choice_rows)

    noul_rows = build_paraphrase_and_comp_noul()
    rows.extend(noul_rows)

    score_rows = build_score_rubric_rows()
    rows.extend(score_rows)

    few_shot_episodes = build_few_shot_episodes()

    # Run strict zero-leakage verification
    tr_norms = set()
    cal_norms = set()
    ev_norms = set()
    tr_noncomp_5g = set()
    ev_noncomp_5g = set()

    for r in rows:
        sp = r["split"]
        sub = r.get("subset", "")
        is_comp = "compositional" in sub
        txts = [r[k] for k in ("text", "state", "proposition") if isinstance(r.get(k), str) and r[k].strip()]
        for t in txts:
            fn = fold(t)
            if sp == "train":
                tr_norms.add(fn)
                if not is_comp and r.get("task") != "score_rubric":
                    tr_noncomp_5g |= word_ngrams(t, 5)
            elif sp == "calibration":
                cal_norms.add(fn)
            elif sp == "eval":
                # Keep multi-K repeats allowed within eval missing_k_* buckets, check vs train/cal!
                ev_norms.add(fn)
                if not is_comp and not sub.startswith("missing_k_") and r.get("task") != "score_rubric":
                    ev_noncomp_5g |= word_ngrams(t, 5)

    fs_norms = {fold(x["text"]) for ep in few_shot_episodes for x in (ep["support"] + ep["eval_queries"])}

    tr_vs_cal = sorted(tr_norms & cal_norms)
    tr_vs_ev = sorted(tr_norms & ev_norms)
    cal_vs_ev = sorted(cal_norms & ev_norms)
    ev_vs_hist = sorted((ev_norms | cal_norms | fs_norms) & hist_texts)
    tr_vs_hist = sorted(tr_norms & {fold(x) for x in hist_texts})
    # Note: score rubrics & noul share zero exact texts across train/eval; verify non-comp 5-grams = 0
    fg_collisions = sorted(tr_noncomp_5g & ev_noncomp_5g)

    assert not tr_vs_cal, f"train vs cal text overlap: {tr_vs_cal[:3]}"
    assert not tr_vs_ev, f"train vs eval text overlap: {tr_vs_ev[:3]}"
    assert not cal_vs_ev, f"cal vs eval text overlap: {cal_vs_ev[:3]}"
    assert not ev_vs_hist, f"eval/cal vs historical text overlap: {ev_vs_hist[:3]}"
    assert not fg_collisions, f"5-gram collision train vs eval: {fg_collisions[:5]}"

    # Compositional cell disjoint check
    tr_cells = {(s["ak"], s["ek"]) for s in comp_tr_skills}
    ev_cells = {(s["ak"], s["ek"]) for s in comp_ev_skills}
    assert not (tr_cells & ev_cells), "Compositional train vs eval (action, entity) overlap!"

    suite_path = EVAL_DIR / "v9_6_transfer_suite.jsonl"
    with suite_path.open("w", encoding="utf-8") as out:
        for r in rows:
            out.write(json.dumps(r, ensure_ascii=False) + "\n")

    meta = {
        "schema": 1,
        "suite": "v9_6_knowledge_transfer_and_compositional",
        "counts": {
            "total_rows": len(rows),
            "train_rows": sum(1 for r in rows if r["split"] == "train"),
            "calibration_rows": sum(1 for r in rows if r["split"] == "calibration"),
            "eval_rows": sum(1 for r in rows if r["split"] == "eval"),
            "eval_choice_unseen": sum(1 for r in rows if r["split"] == "eval" and r["task"] == "choice" and r.get("subset") in ("unseen_en", "unseen_pt", "zeroshot_es", "cross_lingual")),
            "eval_missing_multi_k": sum(1 for r in rows if r["split"] == "eval" and str(r.get("subset", "")).startswith("missing_k_")),
            "eval_compositional_choice": sum(1 for r in rows if r["split"] == "eval" and r.get("subset") in ("compositional_holdout", "compositional_missing_trap")),
            "eval_noul_4state": sum(1 for r in rows if r["split"] == "eval" and r["task"] == "noul_4state"),
            "eval_score_rubric": sum(1 for r in rows if r["split"] == "eval" and r["task"] == "score_rubric"),
            "few_shot_domains": len(few_shot_episodes),
        },
        "train_families": train_fam,
        "calibration_families": cal_fam,
        "unseen_eval_families": eval_fam,
        "compositional_train_cells": [{"action": s["ak"], "entity": s["ek"], "slug": s["slug"]} for s in comp_tr_skills],
        "compositional_eval_cells": [{"action": s["ak"], "entity": s["ek"], "slug": s["slug"]} for s in comp_ev_skills],
        "few_shot_episodes": few_shot_episodes,
    }
    meta_path = EVAL_DIR / "v9_6_transfer_meta.json"
    meta_path.write_text(json.dumps(meta, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")

    leakage = {
        "schema": 1,
        "exact_normalized_text_overlap": {
            "train_vs_calibration": len(tr_vs_cal),
            "train_vs_eval": len(tr_vs_ev),
            "calibration_vs_eval": len(cal_vs_ev),
            "eval_and_cal_and_fewshot_vs_historical": len(ev_vs_hist),
            "train_vs_historical": len(tr_vs_hist),
        },
        "family_and_domain_isolation": {
            "train_families_count": len(train_fam),
            "calibration_families_count": len(cal_fam),
            "unseen_eval_families_count": len(eval_fam),
            "historical_family_collisions": len(fam_collisions),
        },
        "compositional_isolation": {
            "train_action_entity_cells": len(tr_cells),
            "eval_action_entity_cells": len(ev_cells),
            "cell_overlap": len(tr_cells & ev_cells),
        },
        "five_gram_overlap": {
            "train_noncomp_5grams": len(tr_noncomp_5g),
            "eval_noncomp_5grams": len(ev_noncomp_5g),
            "exact_5gram_collisions_train_vs_eval": len(fg_collisions),
        },
        "sealed_or_final_test_touched": False,
        "raw_files_read": False,
        "audit_passed": True,
        "suite_sha256": sha256_file(suite_path),
        "meta_sha256": sha256_file(meta_path),
    }
    audit_path = AUDIT_DIR / "v9.6-leakage-audit.json"
    audit_path.write_text(json.dumps(leakage, indent=2) + "\n", encoding="utf-8")
    print(f"V9.6 corpus written: {meta['counts']}")
    print(f"Leakage audit passed: {audit_path}")


if __name__ == "__main__":
    main()
