async function* events() {
    for (const [user, amount] of [["A", 7], ["B", 5], ["A", -2]]) {
        yield await Promise.resolve({ user, amount });
    }
}

const balances = new Map();
for await (const { user, amount } of events()) {
    balances.set(user, (balances.get(user) ?? 0) + amount);
}
console.log(JSON.stringify([...balances]));
