// The bettor's FN-DSA-512 (Falcon) key, compiled to WASM from the same library
// the program verifies with (falcon-wasm/, fn-dsa =0.4.0). Loaded on first use.
import init, * as f from "../../falcon-wasm/pkg/falcon_wasm.js";

let ready;
export const falcon = () => (ready ||= init().then(() => f));
