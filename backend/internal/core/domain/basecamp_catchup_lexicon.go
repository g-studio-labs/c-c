package domain

import (
	"regexp"
	"time"
)

// Input-matching lexicon for classifying incoming Basecamp comments from
// Spanish- and English-speaking clients. None of these literals are ever
// emitted by the server.
const catchupQuestionMarks = "?¿"

var catchupPunctTrimPattern = regexp.MustCompile(`^[\s!.,:;¡¿\-_]+|[\s!.,:;¡¿\-_]+$`)

var catchupAckPhrases = []string{
	"thanks", "thank you", "thx", "ty", "gracias", "muchas gracias", "mil gracias",
	"got it", "noted", "understood", "entendido", "enterado", "enterada",
	"ok", "okay", "vale", "de acuerdo", "perfecto", "perfect", "awesome", "great",
	"genial", "excelente", "listo", "recibido", "received", "sounds good",
	"looks good", "all good", "todo bien", "super", "súper", "copy that",
	"gracias, entendido", "gracias, perfecto", "perfecto, gracias", "genial, gracias",
	"ok gracias", "ok, gracias", "thanks, got it", "got it, thanks", "sounds good, thanks",
}

var catchupSelfResolvedPhrases = []string{
	"nevermind", "never mind", "disregard", "already fixed", "we fixed it", "issue resolved",
	"problem solved", "no longer needed", "all set now", "no action needed",
	"ya quedó", "ya quedo", "ya lo resolvimos", "ya se resolvió", "ya se resolvio",
	"no hace falta", "ya no es necesario", "cancelamos esto", "caso cerrado", "omitir",
}

var catchupStatusPrefixes = []string{
	"fyi", "for your information", "para su conocimiento", "status update", "status:",
	"update:", "actualización", "actualizacion", "avance:", "avances:", "nota:", "note:",
	"just an update", "keeping you posted", "solo para avisar", "sólo para avisar",
	"les aviso", "te aviso", "les comparto", "te comparto", "solo informando", "sólo informando",
}

var catchupStatusMarkers = []string{
	"no action needed", "no requiere acción", "no requiere accion", "sin acción requerida",
	"para que estén enterados", "para que esten enterados", "de nuestro lado ya quedó",
	"de nuestro lado ya quedo", "lo vemos internamente", "we will handle this internally",
	"we're handling this", "we are working on it", "estamos trabajando en ello",
	"queda pendiente de nuestro lado", "already completed on our side",
}

var catchupTeamAskSignals = []string{
	"can you", "could you", "would you", "will you", "please", "por favor",
	"need you", "we need", "necesitamos", "favor de", "help", "ayuda", "ayúdenos",
	"review", "revisar", "revisen", "check", "checar", "chequen", "confirm", "confirmar", "confirmen",
	"approve", "aprobar", "aprueben", "send us", "envíen", "envien", "mándenos", "mandenos",
	"let me know", "let us know", "avísenme", "avisenme", "avísenos", "avisenos",
	"fix", "corregir", "corrijan", "update us", "deploy", "desplegar", "urgente", "urgent", "asap",
}

var (
	catchupTodayPhrases    = []string{"today", "hoy", "eod", "end of day", "para hoy"}
	catchupTomorrowPhrases = []string{"tomorrow", "mañana"}
)

var catchupWeekdayPhrases = []struct {
	wd      time.Weekday
	phrases []string
}{
	{time.Monday, []string{"by monday", "this monday", "para el lunes", "el lunes"}},
	{time.Tuesday, []string{"by tuesday", "this tuesday", "para el martes", "el martes"}},
	{time.Wednesday, []string{"by wednesday", "this wednesday", "para el miércoles", "para el miercoles", "el miércoles", "el miercoles"}},
	{time.Thursday, []string{"by thursday", "this thursday", "para el jueves", "el jueves"}},
	{time.Friday, []string{"by friday", "this friday", "para el viernes", "el viernes"}},
}

var catchupUrgentKeywords = []string{
	"urgent", "urgente", "asap", "blocker", "bloqueante", "bloqueado", "blocked",
	"critical", "crítico", "critico", "outage", "caído", "caido", "production down",
	"immediately", "inmediato", "hoy mismo", "eod",
}

var catchupHighKeywords = []string{
	"soon", "pronto", "cuanto antes", "priority", "prioridad", "prioritario",
	"important", "importante", "tomorrow", "mañana", "esta semana", "this week",
}

var (
	catchupDecideKeywords = []string{"decide", "decidir", "decisión", "decision", "option", "opción", "opcion", "approve", "aprobar", "aprueben"}
	catchupObtainKeywords = []string{"access", "acceso", "credential", "credencial", "password", "archivo", "file", "send", "enviar", "mandar", "provide", "compartir"}
	catchupTestKeywords   = []string{"test", "probar", "prueben", "qa", "verify", "verificar"}
)
