import { addMonths } from '../node_modules/date-fns/addMonths.js';

console.log(addMonths(new Date('2024-01-31T00:00:00Z'), 1).toISOString());
