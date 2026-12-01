import { offset } from "./static.js";

declare function mark(value: number): void;

const addOffset = (value: number) => value + offset;
const load = async () => import("./dynamic.js");
mark(addOffset(1));
mark((await load()).ready);
mark(3);
