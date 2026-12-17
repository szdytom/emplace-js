import { format, addMonths } from '../node_modules/date-fns/index.js';

console.log(format(addMonths(new Date('2024-01-31T12:00:00Z'), 1), 'yyyy-MM-dd EEEE'));
