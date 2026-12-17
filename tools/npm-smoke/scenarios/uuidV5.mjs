import { v5 } from '../node_modules/uuid/dist/index.js';

console.log(v5('example.com', v5.DNS), v5('example.org', v5.DNS));
