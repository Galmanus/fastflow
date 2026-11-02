import React from "react";
import { createRoot } from "react-dom/client";
import { PrivyProvider } from "@privy-io/react-auth";
import { toSolanaWalletConnectors } from "@privy-io/react-auth/solana";
import { createSolanaRpc, createSolanaRpcSubscriptions } from "@solana/kit";

// External Solana wallet connectors (Phantom, Solflare, …). Login stays email-only
// (that is the identity/KYC); users connect their own wallets from inside the dashboard.
const solanaConnectors = toSolanaWalletConnectors();
import App from "./App.jsx";
import "./styles.css";

const appId = import.meta.env.VITE_PRIVY_APP_ID;

const root = createRoot(document.getElementById("root"));

if (appId) {
  root.render(
    <PrivyProvider
      appId={appId}
      config={{
        loginMethods: ["email"],
        appearance: { theme: "dark", accentColor: "#F5B83E", walletChainType: "solana-only" },
        embeddedWallets: { solana: { createOnLogin: "users-without-wallets" }, ethereum: { createOnLogin: "off" } },
        externalWallets: { solana: { connectors: solanaConnectors } },
        solana: {
          rpcs: {
            "solana:devnet": {
              rpc: createSolanaRpc("https://api.devnet.solana.com"),
              rpcSubscriptions: createSolanaRpcSubscriptions("wss://api.devnet.solana.com"),
            },
          },
        },
      }}
    >
      <App privy />
    </PrivyProvider>,
  );
} else {
  root.render(<App privy={false} />);
}
