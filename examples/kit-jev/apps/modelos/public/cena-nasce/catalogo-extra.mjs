// Extra catalog for "Speak and the Scene Is Born": 606 real-world things (in three batches, the last
// only objects: food, weapons, tools, music, toys, and house) and 407 Minecraft things. The lists live in their own files so
// app.config.mjs stays readable; here we only turn rows into catalog objects.
import { MUNDO_REAL } from './catalogo-real.mjs';
import { MUNDO_REAL_2 } from './catalogo-real-2.mjs';
import { MUNDO_REAL_3 } from './catalogo-objetos.mjs';
import { MINECRAFT } from './catalogo-minecraft.mjs';
import { MINECRAFT_2 } from './catalogo-minecraft-2.mjs';
import { PERSONAGENS_100 } from './catalogo-personagens-100.mjs';
import { ANIMAIS_100 } from './catalogo-animais-100.mjs';
import { CASAS_100 } from './catalogo-casas-100.mjs';

// emoji → file in assets/emoji/. The downloader (tools/baixar-emoji.mjs) uses this same table.
export function codigoEmoji(e) {
  return [...e]
    .map((ch) => ch.codePointAt(0))
    .filter((cp) => cp !== 0xfe0f && cp !== 0xfe0e)   // variation selector does not enter the file name
    .map((cp) => cp.toString(16))
    .join('-');
}

const deLinha = ([id, nome, emoji, altura, olha, tipo, ...apelidos]) => ({
  id,
  nome,
  emoji,
  altura,
  olha,
  tipo,
  apelidos: [...new Set([nome, ...apelidos].map((a) => String(a).toLowerCase().trim()).filter(Boolean))],
  img: `emoji/${codigoEmoji(emoji)}.svg`,
});

const REAIS = [...MUNDO_REAL, ...MUNDO_REAL_2, ...MUNDO_REAL_3];
const MINECRAFTS = [...MINECRAFT, ...MINECRAFT_2];
const expandido = (linhas, extras = {}) => linhas.map((linha) => ({ ...deLinha(linha), ...extras }));

export const CATALOGO_EXTRA = [
  ...[...REAIS, ...MINECRAFTS].map(deLinha),
  ...expandido(PERSONAGENS_100),
  ...expandido(ANIMAIS_100, { animal: true }),
  ...expandido(CASAS_100, { fundo: true, casa: true }),
];

// groups the interface uses to filter/count
export const GRUPOS_EXTRA = {
  real: REAIS.length,
  minecraft: MINECRAFTS.length,
  emojis: [...new Set(CATALOGO_EXTRA.map((item) => item.emoji).filter(Boolean))].map((emoji) => ({ emoji, codigo: codigoEmoji(emoji) })),
};
