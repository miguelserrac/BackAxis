import type { DictionarySkill } from "./en";

/** Textos en castellano de las pruebas que distinguen la habilidad de la suerte. */
export const esSkill: DictionarySkill = {
  skill: {
    title: "¿Habilidad o suerte?",
    dsr: "Sharpe deflactado",
    dsrHint: "Probabilidad de que el Sharpe real de la mejor combinación supere al mejor que daría la pura suerte tras tantos intentos. A partir del 95 % resulta convincente.",
    dsrNone: "Necesita al menos 2 combinaciones con Sharpe y 30 velas.",
    sharpe: "Sharpe de la mejor",
    luck: "Sharpe por suerte",
    luckHint: "Sharpe anualizado más alto que cabe esperar de tantas combinaciones sin ninguna habilidad.",
    trials: "Intentos",
    trialsHint: "Combinaciones probadas con un Sharpe definido. Cuantas más pruebas, más fácil es dar con una buena por azar.",
    track: "Historial necesario",
    trackHint: "Velas necesarias para confiar al 95 % en que el Sharpe supera a la suerte. La prueba ha usado {n} velas.",
    trackNever: "El Sharpe no supera a la suerte: ningún historial bastaría.",
    trackValue: "{bars} velas · {years} años",
  },
};
