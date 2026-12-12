import { openOverlay } from "herdr";

// Capture the clicked row, not the focused terminal. Remote addresses include the machine.
export function addressMenu(address) {
  return (_event, cx) => {
    if (!address) return;
    cx.stop_propagation();
    openOverlay({ mod: "gitui", kind: "popup", width: 172, height: 41, props: { hcAddress: address } });
  };
}
