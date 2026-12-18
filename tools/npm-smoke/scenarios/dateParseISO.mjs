import { parseISO } from '../node_modules/date-fns/parseISO.js';

const date = parseISO('2025-12-01Z');
if (Number.isNaN(date.getTime())) throw new Error('Unexpected invalid date');
console.log(date.toISOString());
