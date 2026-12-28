import { createTheme } from "@openuidev/react-ui"

// Single source of truth binding OpenUI's interactive accent tokens (primary buttons,
// switches, focus rings, brand text) to Traday's pine-green palette (--accent).
export const tradayLightTheme = createTheme({
  interactiveAccentDefault: "#487766",
  interactiveAccentHover: "#3d6758",
  interactiveAccentPressed: "#355a4d",
  interactiveAccentDisabled: "rgba(72, 119, 102, 0.42)",
  textAccentPrimary: "#ffffff",
  textAccentSecondary: "rgba(255, 255, 255, 0.72)",
  textAccentTertiary: "rgba(255, 255, 255, 0.35)",
  textBrand: "#487766",
  borderAccent: "rgba(72, 119, 102, 0.18)",
  borderAccentEmphasis: "rgba(72, 119, 102, 0.42)",
})

export const tradayDarkTheme = createTheme({
  interactiveAccentDefault: "#8aceb6",
  interactiveAccentHover: "#9dd8c3",
  interactiveAccentPressed: "#78bfa6",
  interactiveAccentDisabled: "rgba(138, 206, 182, 0.38)",
  textAccentPrimary: "#12201b",
  textAccentSecondary: "rgba(18, 32, 27, 0.72)",
  textAccentTertiary: "rgba(18, 32, 27, 0.4)",
  textBrand: "#8aceb6",
  borderAccent: "rgba(138, 206, 182, 0.26)",
  borderAccentEmphasis: "rgba(138, 206, 182, 0.48)",
})
