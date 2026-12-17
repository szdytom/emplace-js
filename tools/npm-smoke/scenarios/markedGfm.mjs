import { marked } from '../node_modules/marked/lib/marked.esm.js';

console.log(JSON.stringify(marked.parse('|a|b|\n|-|-|\n|1|2|\n\n- [x] done\n\n~~old~~')));
