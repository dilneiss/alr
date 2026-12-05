import { readFileSync } from 'node:fs';

const src = readFileSync('crates/alr-cli/src/playground_server.rs', 'utf8');
const start = src.lastIndexOf('r#####"<!DOCTYPE html>');
const html = src.slice(start, src.indexOf('"#####', start));
const dict = JSON.parse(readFileSync('static/alr-i18n-en.json', 'utf8'));
const norm = (s) => s.replace(/\s+/g, ' ').trim();
const has = (s) => Object.prototype.hasOwnProperty.call(dict, norm(s));

const block = html.slice(html.indexOf('const PRESETS = {'), html.indexOf('const GD_PRESETS'));
let id = '';
for (const line of block.split('\n')) {
  const mId = /^\s*id: "([a-z0-9_]+)",$/.exec(line);
  if (mId) { id = mId[1]; continue; }
  const mName = /^\s*name: "((?:\\.|[^"\\])*)",$/.exec(line);
  if (mName && id) {
    console.log(`${has(mName[1]) ? 'OK  ' : 'MISS'} name ${id}: ${norm(mName[1])}`);
    continue;
  }
  const mDesc = /^\s*description: "((?:\\.|[^"\\])*)",$/.exec(line);
  if (mDesc && id) {
    console.log(`${has(mDesc[1]) ? 'OK  ' : 'MISS'} desc ${id}: ${norm(mDesc[1])}`);
  }
}
