// Numbers on this page come from runs, never from estimates.
//   copycat: docs/copycat-live-2026-12-07.json (Solana devnet, 7 Dec 2026)
//   program: programs/vineland-market/tests/market.rs (LiteSVM, the compiled .so)
export const copycat = {
  date: "Dec 7, 2026",
  open: {
    whaleTx: "4UGPefE41oqQvbHtRpdoYv5wf2REent2CZsaEo9Gc1xPTXcdp3on9oHczUFUYyvHjmKjjpzzjKrz8RZjko2zkkEf",
    seenMs: 3909,
    copyMs: 3101,
    copyTx: "F6raa2UFpK757qGZW7n41PfJdPwex1iH8JbuspxBkEKQRRUTnnWpnM658jmPBu7hAqMDZdR7W9BiAWVFsJmWo1i",
  },
  sealed: {
    openTx: "2M3taQZsjWGo2ouSW2Uzyx2iQogTcPm5AQNGFu2sVzAxR5qBHYiyD6q2P89cDwGiaPs1VZXTDERWeVaE8p2hV7GG",
    sealTx: "548X6ybUwfV6qGr7jKh4r6wy77aAadZ7BN2UFJgHo3TvXet3sfiAdHJqGbLmaXNjU7MqBZHL8KHJ47r7QmiKAXAT",
    whaleTxs: 0,
    signals: 0,
  },
};

// One verified bet on devnet, 7 Dec 2026: first staged tx 16:26:39, seal 16:38:13.
export const sealRun = { secs: 694 };

export const falconFacts = {
  sigBytes: 666,
  vkBytes: 897,
  claimCu: 620005,
  verifyTxs: 213,
};
