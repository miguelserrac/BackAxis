import type { DictionarySkill } from "./en";

/** Textos en castellano de las pruebas que distinguen la habilidad de la suerte. */
export const esSkill: DictionarySkill = {
  skill: {
    title: "¿Habilidad o suerte?",
    computing: "Midiendo el sobreajuste",
    dsr: "Sharpe deflactado",
    dsrHint: "Probabilidad de que el Sharpe real de la mejor combinación supere al mejor que daría la pura suerte tras tantos intentos. A partir del 95 % resulta convincente.",
    dsrNone: "Necesita al menos 2 combinaciones con Sharpe y 30 velas.",
    sharpe: "Sharpe de la mejor",
    luck: "Sharpe por suerte",
    luckHint: "Sharpe anualizado más alto que cabe esperar de tantas combinaciones sin ninguna habilidad.",
    trials: "Intentos",
    trialsHint: "Combinaciones probadas con un Sharpe definido. Cuantas más pruebas, más fácil es dar con una buena por azar.",
    split: "Ahora / antes",
    counter: "Intentos guardados",
    counterHint: "Combinaciones distintas probadas con este símbolo, temporalidad y estrategia, en el optimizador o en backtests manuales. No se conocen los intentos anteriores a la versión 0.9.0.",
    reset: "Reiniciar el contador",
    confirmReset: "¿Reiniciar el contador de intentos de {strategy} en {symbol} · {timeframe}? El Sharpe deflactado olvidará las {n} combinaciones ya probadas y parecerá mejor de lo que es.",
    resetDone: "Contador de intentos reiniciado",
    resetDoneBody: "Se aplicará desde la próxima optimización.",
    resetFailed: "No se ha podido reiniciar el contador de intentos",
    track: "Historial necesario",
    trackHint: "Velas necesarias para confiar al 95 % en que el Sharpe supera a la suerte. La prueba ha usado {n} velas.",
    trackNever: "El Sharpe no supera a la suerte: ningún historial bastaría.",
    trackValue: "{bars} velas · {years} a",
    pbo: "Probabilidad de sobreajuste",
    pboHint: "PBO: entre {n} formas de partir el historial en dos mitades, con qué frecuencia la mejor combinación de una mitad queda en la peor mitad de la clasificación de la otra. Hasta el 20 % tranquiliza; por encima del 50 % es peor que elegir al azar.",
    pboNone: "Necesita al menos 10 combinaciones válidas y 160 velas.",
    loss: "Pierde fuera de muestra",
    lossHint: "Con qué frecuencia la mejor combinación de una mitad tiene un Sharpe negativo en la otra.",
  },
};
