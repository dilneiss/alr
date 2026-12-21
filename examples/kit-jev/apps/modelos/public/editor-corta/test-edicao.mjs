/**
 * Tests editing for the "Editor That Cuts While You Speak" app without a microphone:
 * feeds the editing module with Jev answers (as if they came from the learner) and checks
 * when a sentence leaves the cut.
 *
 * Golden rule: NOTHING leaves the cut unless the person asks — only when the sentence is
 * really hesitation, behind-the-scenes talk, a restart of the previous sentence, or an order arrived ("cut this").
 *
 * Usage: node apps/modelos/public/editor-corta/test-edicao.mjs
 */
import assert from 'node:assert/strict';
import { criarEdicao, dividir } from './emenda.mjs';

const resp = ({ tipo = 'conteudo', p = 0.9, refaz = 0, continua = 0, apagar = 0 } = {}) => ({
  tipo: { probabilities: { conteudo: tipo === 'conteudo' ? p : 1 - p, [tipo]: tipo === 'conteudo' ? 1 - p : p } },
  ...(refaz ? { refaz: { noul: refaz } } : {}),
  ...(continua ? { continua: { noul: continua } } : {}),
  ...(apagar ? { apagar: { noul: apagar } } : {}),
});

const nova = (ed, texto, extra = {}) => {
  const f = ed.nova(texto, extra);
  return f;
};

// 1) a long content sentence STAYS even when classified as behind-the-scenes with medium confidence
{
  const ed = criarEdicao();
  const f = nova(ed, 'hoje eu vou mostrar tres jeitos de gravar um video sem editar depois');
  ed.aplicar(f, resp({ tipo: 'bastidor', p: 0.62 }));
  assert.equal(f.status, 'mantida', 'a long sentence must not leave on weak evidence');
}

// 2) real short behind-the-scenes talk LEAVES
{
  const ed = criarEdicao();
  const a = nova(ed, 'o primeiro passo e organizar o material');
  ed.aplicar(a, resp());
  const f = nova(ed, 'ops errei de novo');
  ed.aplicar(f, resp({ tipo: 'bastidor', p: 0.9 }));
  assert.equal(f.status, 'cortada', 'short behind-the-scenes talk must leave');
}

// 3) restart of the SAME sentence (same beginning) removes the previous attempt
{
  const ed = criarEdicao();
  const a = nova(ed, 'o segundo jeito e gravar em blocos curtos');
  ed.aplicar(a, resp());
  const b = nova(ed, 'o segundo jeito e gravar em blocos curtos de um minuto cada');
  ed.aplicar(b, resp({ refaz: 0.2 }));
  assert.equal(b.status, 'mantida', 'the new attempt stays');
  assert.equal(a.status, 'cortada', 'the old attempt leaves');
}

// 4) continuing the topic (without repeating the beginning) does NOT remove the previous sentence
{
  const ed = criarEdicao();
  const a = nova(ed, 'eu gosto de gravar de manha');
  ed.aplicar(a, resp());
  const b = nova(ed, 'a luz da manha deixa a imagem muito melhor');
  ed.aplicar(b, resp({ refaz: 0.2 }));
  assert.equal(a.status, 'mantida', 'a new topic must not drop the previous sentence');
  assert.equal(b.status, 'mantida');
}

// 5) a spoken order ("cut this") comes from the command detector and drops the previous sentence
{
  const partes = dividir('o video ficou bom, corta isso');
  const cmd = partes.find((p) => p.comando);
  assert.ok(cmd, 'the order must be recognized');
  const ed = criarEdicao();
  const a = nova(ed, 'o video ficou bom');
  ed.aplicar(a, resp());
  const c = nova(ed, cmd.texto, { comando: cmd.comando });
  ed.aplicar(c, null);
  assert.equal(a.status, 'cortada', 'the order cuts what came before');
  assert.equal(c.status, 'cortada', 'the order itself also does not enter the cut');
}

// 6) a normal sentence with the word "cut" in the middle (not an order) STAYS
{
  const partes = dividir('e o terceiro jeito e deixar o editor cortar os erros enquanto voce fala');
  assert.equal(partes.filter((p) => p.comando).length, 0, 'talking about cutting is not ordering a cut');
  const ed = criarEdicao();
  const f = nova(ed, 'e o terceiro jeito e deixar o editor cortar os erros enquanto voce fala');
  ed.aplicar(f, resp());
  assert.equal(f.status, 'mantida');
}

// 7) a half-finished sentence without continuation leaves at the end, and a continued one stays
{
  const ed = criarEdicao();
  const a = nova(ed, 'o primeiro jeito e');
  ed.aplicar(a, resp({ tipo: 'metade', p: 0.8 }));
  assert.equal(a.status, 'suspensa', 'the half-finished sentence waits for the next sentence');
  ed.resolverFim();
  assert.equal(a.status, 'cortada', 'without continuation, the half-finished sentence does not enter the cut');
}

// 8) short hesitation in the middle of the recording LEAVES
{
  const ed = criarEdicao();
  const a = nova(ed, 'o segundo jeito e gravar em blocos');
  ed.aplicar(a, resp());
  const h = nova(ed, 'e tipo assim');
  ed.aplicar(h, resp({ tipo: 'hesitacao', p: 0.88 }));
  assert.equal(h.status, 'cortada');
  assert.equal(a.status, 'mantida', 'the hesitation must not take the good sentence with it');
}

console.log('OK — nothing leaves the cut without a reason: long sentence protected, restart cuts only the old attempt, explicit order works.');
