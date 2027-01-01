// Dai .svg ai .bgra (64x64, premoltiplicati) che finiscono nel programma. Serve: npm i @resvg/resvg-js
const { Resvg } = require('@resvg/resvg-js'), fs = require('fs'), path = require('path');
const LATO = 64, BORDO = 1.5; // un po' d'aria, come nelle icone delle app
for (const f of fs.readdirSync(__dirname).filter(f => f.endsWith('.svg'))) {
  const dentro = fs.readFileSync(path.join(__dirname, f), 'utf8').replace(/currentColor/g, '#f4f4f8')
    .replace(/(height|width)="1em"/g, '$1="24"').replace('viewBox="0 0 24 24"', `viewBox="${-BORDO} ${-BORDO} ${24 + 2 * BORDO} ${24 + 2 * BORDO}"`);
  const { pixels, width, height } = new Resvg(dentro, { fitTo: { mode: 'width', value: LATO } }).render();
  if (width !== LATO || height !== LATO) throw new Error(`${f}: ${width}x${height}`);
  const p = Buffer.from(pixels); // RGBA premoltiplicato
  for (let i = 0; i < p.length; i += 4) [p[i], p[i + 2]] = [p[i + 2], p[i]];
  fs.writeFileSync(path.join(__dirname, f.replace('.svg', '.bgra')), p);
}
