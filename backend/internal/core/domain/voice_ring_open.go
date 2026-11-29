package domain

import "time"

// OpenRing: un timbre que sigue sonando, mientras suena.
//
// El timbre no es estado de la app (ver VoiceRing): esto sólo existe para que,
// cuando la persona llamada pida el pase de la sala, el servidor sepa a quién
// decirle que contestó (command-and-control-588). Va en la base y no en la
// memoria del proceso porque cac-service corre con dos réplicas: el timbre
// puede entrar por una y el pase pedirse en la otra. Una fila caducada no
// estorba a nadie: no se contesta y se barre al contestar en esa sala.
//
// Vuelta atrás: `DROP TABLE voice_rings`. Nada más la lee.
type OpenRing struct {
	Room      string    `gorm:"primaryKey;size:128"`
	CalleeID  string    `gorm:"primaryKey;size:64"`
	CallerID  string    `gorm:"primaryKey;size:64"`
	ExpiresAt time.Time `gorm:"not null;index"`
}

func (OpenRing) TableName() string { return "voice_rings" }
