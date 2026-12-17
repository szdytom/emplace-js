import { marked } from '../node_modules/marked/lib/marked.esm.js';

console.log(JSON.stringify(marked.parse('# Test\n\n**bold** and [link](https://example.org)')));
