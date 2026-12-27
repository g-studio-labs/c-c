package http

import "github.com/guz-studio/cac/backend/internal/core/service"

// UseMailer pone un correo de mentira en el router que se arme después.
func UseMailer(m service.Mailer) (restore func()) {
	previous := mailerFactory
	mailerFactory = func() service.Mailer { return m }
	return func() { mailerFactory = previous }
}
