// Creato da LiquidNotch: accende il notch quando l'agente aspetta una risposta.
// Si toglie dalle impostazioni di LiquidNotch, oppure cancellando questo file.
import { spawn } from "node:child_process"

const EXE = "@EXE@"

function dillo(cosa, id, cartella) {
  try {
    const p = spawn(EXE, ["--agente", "@AGENTE@", cosa], { stdio: ["pipe", "ignore", "ignore"], windowsHide: true })
    p.on("error", () => {})
    p.stdin.on("error", () => {})
    p.stdin.end(JSON.stringify({ session_id: id, cwd: cartella }))
  } catch {}
}

export const LiquidNotch = async ({ directory }) => {
  // Le domande aperte: sessione, e l'attesa prima di dirlo. Chi riceve un sì automatico non fa in tempo ad accendere niente
  const aperte = new Map()
  const chiudi = (id) => {
    const a = aperte.get(id)
    if (!a) return
    aperte.delete(id)
    clearTimeout(a.timer)
    if (a.detta) dillo("fine", id, directory)
  }
  return {
    event: async ({ event }) => {
      const p = event?.properties ?? {}
      if (event?.type === "permission.asked" || event?.type === "question.asked") {
        const a = { sessione: p.sessionID, detta: false }
        a.timer = setTimeout(() => {
          a.detta = true
          dillo("chiede", p.id, directory)
        }, 300)
        aperte.set(p.id, a)
      } else if (/^(permission|question)\.(replied|rejected)$/.test(event?.type)) {
        chiudi(p.requestID)
      } else if (event?.type === "session.idle" || event?.type === "session.error") {
        for (const [id, a] of [...aperte]) if (a.sessione === p.sessionID) chiudi(id)
      }
    },
  }
}
