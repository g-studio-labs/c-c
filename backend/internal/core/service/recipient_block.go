package service

import "sync/atomic"

// A una cuenta de cliente no le llega campana, evento ni aviso al teléfono,
// aunque siga asignada o siguiendo algo de cuando era del equipo. Un solo
// enchufe porque NotificationService se construye en muchos sitios; lo pone
// InitRoutes. Con `orgID` se veta además lo de una organización que dejó para
// ser cliente suyo.
var recipientBlock atomic.Pointer[func(userID, orgID string) bool]

// SetRecipientBlock: ver recipientBlock.
func SetRecipientBlock(fn func(userID, orgID string) bool) { recipientBlock.Store(&fn) }

func recipientBlocked(userID, orgID string) bool {
	fn := recipientBlock.Load()
	return fn != nil && *fn != nil && (*fn)(userID, orgID)
}
