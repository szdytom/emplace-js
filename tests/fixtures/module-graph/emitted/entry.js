import { offset } from "./static.js";
const addOffset = (value) => value + offset;
const load = async () => import("./dynamic.js");
mark(addOffset(1));
mark((await load()).ready);
mark(3);
