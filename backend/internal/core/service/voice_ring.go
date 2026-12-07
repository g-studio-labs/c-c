package service

import (
	"errors"
	"time"

	"github.com/google/uuid"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/events"
	lg "github.com/guz-studio/cac/backend/internal/core/logger"
)

// ErrRingOutsider: llamar a alguien que no está en esta organización.
//
// Se distingue de «no existe» porque la respuesta es distinta: quien llama
// eligió a esa persona de una lista, así que si la respuesta fuera 404 la
// pantalla diría «no encontrado» de alguien que está viendo delante.
var ErrRingOutsider = errors.New("that person is not in this organization")

// TimbreTTL es cuánto suena un timbre antes de rendirse.
//
// Veinte segundos porque es el tiempo en el que alguien que está delante de la
// pantalla contesta, y el doble de lo que aguanta alguien que no. Sin un tope,
// un timbre que nadie recoge suena hasta que se cierra la app — y quien llamó
// ya se fue a hacer otra cosa.
const TimbreTTL = 20 * time.Second

// Timbrar hace sonar el teléfono de una persona para que entre a esta sala.
//
// Dos comprobaciones y ninguna más: que quien llama pertenezca a la
// organización del espacio —eso ya lo hizo el handler al resolverlo— y que a
// quien llama también. La segunda es la que impide convertir esto en un
// pulsador para molestar a cualquiera cuyo id se conozca.
//
// El aviso va **dirigido a una persona**, no a la organización. El hub sabe
// hacerlo (`Event.UserID`), y es lo que hace que el teléfono suene en un solo
// sitio en vez de en todos los escritorios del equipo.
func (s *TaskService) Timbrar(sp *domain.TaskSpace, de domain.VoiceCaller, aUserID string) (*domain.VoiceRing, error) {
	if aUserID == "" || aUserID == de.ID {
		// Llamarse a uno mismo no es un error del servidor, pero tampoco es
		// nada: sonaría en el propio escritorio desde el que se pulsó.
		return nil, ErrRingOutsider
	}
	if _, err := s.orgs.GetMembership(sp.OrgID, aUserID); err != nil {
		return nil, ErrRingOutsider
	}

	timbre := &domain.VoiceRing{
		RingID:    uuid.NewString(),
		SpaceID:   sp.ID,
		OrgID:     sp.OrgID,
		SpaceName: sp.Name,
		From:      de,
		ExpiresAt: time.Now().UTC().Add(TimbreTTL),
	}
	if s.rings != nil {
		if err := s.rings.Ring(RoomFor(sp.ID), aUserID, de.ID, time.Now().UTC(), timbre.ExpiresAt); err != nil {
			lg.Warn("voice ring: noting the open ring: " + err.Error())
		}
	}
	if s.hub != nil {
		s.hub.Publish(events.Event{
			Type:   "voice.ring",
			OrgID:  sp.OrgID,
			UserID: aUserID,
			Data:   timbre,
		})
	}
	// Al teléfono también (W2): urgente y con la vida del timbre, para que un
	// teléfono que estaba apagado no anuncie, al encenderse, una llamada que
	// colgó hace un rato. La etiqueta es la de esa llamada, para poder quitarla.
	PushToPhone(aUserID, domain.PushMessage{
		Kind: "voice.ring", Title: de.Name, Body: "#" + sp.Name,
		Link: "/chat?space=" + sp.ID, Tag: ringTag(sp.ID, de.ID), OrgID: sp.OrgID,
	}, PushOptions{TTL: TimbreTTL, High: true})
	return timbre, nil
}

// CancelarTimbre calla el teléfono de quien todavía no ha contestado.
//
// Mismo guard: sólo se puede dejar de llamar a alguien de esta organización,
// que es la única a la que se le pudo llamar. Y sólo se cancela **el propio**
// timbre —el evento lleva quién llamaba, y la app de destino sólo se calla si
// coincide— para que un id de más no sirva para colgarle la llamada a otro.
func (s *TaskService) CancelarTimbre(sp *domain.TaskSpace, deUserID, aUserID string) error {
	if aUserID == "" || aUserID == deUserID {
		return ErrRingOutsider
	}
	if _, err := s.orgs.GetMembership(sp.OrgID, aUserID); err != nil {
		return ErrRingOutsider
	}
	if s.rings != nil {
		_ = s.rings.HangUp(RoomFor(sp.ID), deUserID, aUserID)
	}
	if s.hub != nil {
		s.hub.Publish(events.Event{
			Type:   "voice.ring.cancel",
			OrgID:  sp.OrgID,
			UserID: aUserID,
			Data:   &domain.VoiceRingCancel{SpaceID: sp.ID, From: deUserID},
		})
	}
	// Y se quita del teléfono: el service worker cierra la notificación de esa
	// etiqueta en vez de enseñar otra.
	PushToPhone(aUserID, domain.PushMessage{
		Kind: "voice.ring.cancel", Tag: ringTag(sp.ID, deUserID), OrgID: sp.OrgID,
	}, PushOptions{TTL: TimbreTTL, High: true})
	return nil
}

// RechazarTimbre: quien era llamado dice que no. Cierra el timbre, le avisa a
// quien llamaba (el mismo `voice.ring.cancel` con el id de quien rechaza, que
// es lo que ya entienden los clientes) y calla la tarjeta y el teléfono de
// todos los dispositivos de quien rechaza.
func (s *TaskService) RechazarTimbre(sp *domain.TaskSpace, aUserID, deUserID string) error {
	if deUserID == "" || deUserID == aUserID {
		return ErrRingOutsider
	}
	if _, err := s.orgs.GetMembership(sp.OrgID, deUserID); err != nil {
		return ErrRingOutsider
	}
	if s.rings != nil {
		_ = s.rings.HangUp(RoomFor(sp.ID), aUserID, deUserID)
	}
	if s.hub != nil {
		s.hub.Publish(events.Event{
			Type: "voice.ring.cancel", OrgID: sp.OrgID, UserID: deUserID,
			Data: &domain.VoiceRingCancel{SpaceID: sp.ID, From: aUserID},
		})
		s.hub.Publish(events.Event{
			Type: "voice.ring.declined", OrgID: sp.OrgID, UserID: aUserID,
			Data: &domain.VoiceRingDeclined{SpaceID: sp.ID, From: deUserID},
		})
	}
	PushToPhone(aUserID, domain.PushMessage{
		Kind: "voice.ring.cancel", Tag: ringTag(sp.ID, deUserID), OrgID: sp.OrgID,
	}, PushOptions{TTL: TimbreTTL, High: true})
	return nil
}

// EnteredRoom: la persona va a entrar a la sala de este canal (pidió el pase:
// no hay webhook de LiveKit, y es el único momento que el servidor ve). Contesta
// los timbres que le sonaban a esa sala, entrara como entrara: se lo dice a
// quien llamaba y a todos sus dispositivos, que callan la tarjeta y el
// teléfono (command-and-control-588).
func (s *TaskService) EnteredRoom(sp *domain.TaskSpace, userID string) {
	if userID == "" {
		return
	}
	var callers []string
	if s.rings != nil {
		var err error
		if callers, err = s.rings.Answered(RoomFor(sp.ID), userID, time.Now().UTC()); err != nil {
			lg.Warn("voice ring: answering the open rings: " + err.Error())
		}
	}
	if s.hub == nil {
		return
	}
	answered := &domain.VoiceRingAnswered{SpaceID: sp.ID, UserID: userID}
	s.hub.Publish(events.Event{Type: "voice.ring.answered", OrgID: sp.OrgID, UserID: userID, Data: answered})
	for _, caller := range callers {
		s.hub.Publish(events.Event{Type: "voice.ring.answered", OrgID: sp.OrgID, UserID: caller, Data: answered})
		PushToPhone(userID, domain.PushMessage{
			Kind: "voice.ring.cancel", Tag: ringTag(sp.ID, caller), OrgID: sp.OrgID,
		}, PushOptions{TTL: TimbreTTL, High: true})
	}
}

// ringTag: la etiqueta de un timbre en el teléfono. Por sala y por quién llama
// —no por el id del timbre—, porque cancelar sólo sabe esas dos cosas.
func ringTag(spaceID, fromID string) string { return "ring:" + spaceID + ":" + fromID }
