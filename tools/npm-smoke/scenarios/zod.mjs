import { z } from '../node_modules/zod/index.js';

const user = z.object({ name: z.string(), level: z.number().int().positive() });
console.log(user.safeParse({ name: 'A', level: 1 }).success, user.safeParse({ name: 'A', level: -1 }).success);
