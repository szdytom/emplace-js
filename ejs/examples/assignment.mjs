const updates = [];
const state = new Proxy({ hp: 100 }, {
    set(target, key, value) {
        updates.push([key, value]);
        return Reflect.set(target, key, value);
    }
});
Object.assign(state, { hp: 80, shield: 5 });
console.log(JSON.stringify(updates), state.hp + state.shield);
