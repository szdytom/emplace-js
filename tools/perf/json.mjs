const doc = JSON.stringify({items: [1, 2, 3], name: "example", active: true});
let total = 0;
for (let i = 0; i < 1200; i++) {
    const item = JSON.parse(doc);
    item.items[1] += i;
    total += JSON.stringify(item).length;
}
console.log(total);
