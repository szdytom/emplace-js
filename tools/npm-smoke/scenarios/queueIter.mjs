import Queue from '../node_modules/yocto-queue/index.js';

const queue = new Queue();
for (let i = 0; i < 100; i++) {
    queue.enqueue(i);
}
let sum = 0;
for (const n of queue.drain()) {
    sum += n;
}
console.log(sum, queue.size);
