import Decimal from '../node_modules/decimal.js/decimal.mjs';

Decimal.set({ precision: 40 });
console.log(Decimal.acos(-1).toString(), new Decimal(2).ln().toString());
