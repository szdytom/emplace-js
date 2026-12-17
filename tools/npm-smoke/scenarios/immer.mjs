import { produce } from '../node_modules/immer/dist/immer.production.mjs';

const base = { player: { hp: 100 }, items: [1, 2] };
const next = produce(base, draft => {
    draft.player.hp -= 7;
});
console.log(base.player.hp, next.player.hp, base.items === next.items, Object.isFrozen(next));
