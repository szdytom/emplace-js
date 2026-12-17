import kleur from '../node_modules/kleur/index.mjs';

function assert(condition, message) {
    if (!condition) {
        throw new Error(message);
    }
}

kleur.enabled = true;
const error = kleur.bold().red('ERROR');
assert(error === '\x1b[1m\x1b[31mERROR\x1b[22m\x1b[39m', `unexpected error formatting: ${JSON.stringify(error)}`);
const warning = kleur.yellow().bgBlue('warn');
assert(warning === '\x1b[33m\x1b[44mwarn\x1b[39m\x1b[49m', `unexpected warning formatting: ${JSON.stringify(warning)}`);
const nested = kleur.cyan(`start ${kleur.underline('mid')} end`);
assert(nested === '\x1b[36mstart \x1b[4mmid\x1b[24m end\x1b[39m', `unexpected nested formatting: ${JSON.stringify(nested)}`);

kleur.enabled = false;
assert(kleur.bold().red('ERROR') === 'ERROR', 'disabled colors leaked ANSI');
const summary = kleur.green('ok');
kleur.enabled = true;
assert(summary === 'ok', 'captured plain string changed after re-enabling');
console.log(JSON.stringify([error, warning, nested, summary]));
