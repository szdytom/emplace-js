import { v5 } from '../node_modules/uuid/dist/index.js';
const name = Uint8Array.of(101, 120, 97, 109, 112, 108, 101, 46, 99, 111, 109);
const id = v5(name, v5.DNS);
if (id !== 'cfbff0d1-9375-5685-968c-48ce8b15ae17') throw new Error('Unexpected DNS UUID');
console.log(id);
