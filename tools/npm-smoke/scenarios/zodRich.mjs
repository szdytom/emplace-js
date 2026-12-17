import { z } from '../node_modules/zod/index.js';

const party = z.array(z.object({ id: z.coerce.number().int(), skills: z.array(z.string()).min(1) }));
const good = party.parse([{ id: '42', skills: ['jump'] }]);
const bad = party.safeParse([{ id: '0.5', skills: [] }]);
console.log(JSON.stringify(good), JSON.stringify(bad.error.issues.map(i => [i.path, i.code])));
