import { z } from '../node_modules/zod/index.js';

const name = z.string().trim().refine(async s => s.length > 2).transform(s => s.toUpperCase());
console.log(await name.parseAsync('  hello  '), (await name.safeParseAsync('a')).success);
