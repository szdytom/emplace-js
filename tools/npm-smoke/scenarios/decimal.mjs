import Decimal from '../node_modules/decimal.js/decimal.mjs';

console.log(new Decimal('0.1').plus('0.2').toString(), new Decimal(2).sqrt().toFixed(16));
