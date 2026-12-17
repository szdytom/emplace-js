import mitt from '../node_modules/mitt/dist/mitt.mjs';

const bus = mitt();
const log = [];
const handler = n => log.push(n);
bus.on('hit', handler);
bus.on('*', (type, n) => log.push(type + n));
bus.emit('hit', 2);
bus.off('hit', handler);
bus.emit('hit', 3);
console.log(JSON.stringify(log));
