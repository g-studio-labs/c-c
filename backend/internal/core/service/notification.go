package service

import (
	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/i18n"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// Notifier is the small slice of the inbox that other services need: the
// ability to leave somebody a note. Declared as an interface so chat and DMs
// depend on the act and not on the store, and so a service constructed without
// one simply doesn't record — which is what every existing test does.
type Notifier interface {
	Notify(a domain.Aviso)
}

type NotificationService struct {
	repo *repository.NotificationRepository
}

func NewNotificationService(repo *repository.NotificationRepository) *NotificationService {
	return &NotificationService{repo: repo}
}

// Notify records one. Errors are swallowed on purpose: failing to write the
// inbox row must never fail the message that caused it — being told late is a
// nuisance, not being able to speak is a fault.
//
// Recibe un struct y ya no siete cadenas sueltas. Con nueve, `title`, `body`,
// `link`, `via`, `group` y `label` son todas del mismo tipo y el compilador deja
// pasar dos intercambiadas sin decir nada — un aviso que dice el cuerpo donde va
// el título llega a la campana de todo el mundo.
//
// El struct tiene su propio precio, y conviene nombrarlo: un literal que se
// olvide de `Group` compila igual, así que **un sitio nuevo que notifique
// produciría filas no agrupables en silencio**. De ahí la red de abajo.
func (s *NotificationService) Notify(a domain.Aviso) {
	if s == nil || s.repo == nil || a.UserID == "" || recipientBlocked(a.UserID, a.OrgID) {
		return
	}
	// Checked here rather than at every call site: the services that publish
	// events should not each have to remember what somebody wants, and one of
	// them forgetting would be a preference that silently does nothing.
	prefs, prefsErr := s.repo.Prefs(a.UserID)
	if prefsErr == nil && !prefs.Allows(a.Kind) {
		return
	}
	// La red: si quien llama no puso clave, se deduce de la clase y el enlace.
	// Un sitio olvidadizo produce una fila agrupable igualmente, y si su enlace
	// no tiene forma conocida se queda suelta — como antes de que esto
	// existiera. Nunca acaba en el grupo de otro.
	group := a.Group
	if group == "" {
		group = domain.DeriveGroup(a.Kind, a.Link)
	}
	// El título, en el idioma **de quien lo va a leer**.
	//
	// Aquí y no en quien llama, porque aquí es el único sitio que sabe quién es
	// el destinatario: chat y directos publican un evento para varias personas
	// y cada una puede leer en un idioma distinto. La fila se escribe una vez y
	// se lee meses después, así que ésta es la única oportunidad.
	n := &domain.Notification{
		UserID: a.UserID, OrgID: a.OrgID, Kind: a.Kind,
		Title: titleFor(a, s.repo.LocaleOf(a.UserID)), Body: a.Body, Link: a.Link,
		Via:        domain.NormalizeVia(a.Via),
		GroupKey:   group,
		GroupLabel: a.Label,
	}
	if err := s.repo.Add(n); err != nil {
		return
	}
	// Y al diario de la persona (command-and-control-558), con lo mismo que la
	// fila: lo que calló en la campana tampoco llega como evento, porque las
	// preferencias ya se miraron arriba.
	if journalOut != nil {
		_, _, _ = journalOut.Append(notificationEvent(a, n))
	}
	// Y al teléfono, si lo pidió (W2). Después de la fila y con lo mismo que la
	// fila —el título ya en su idioma, el enlace, el grupo como etiqueta—, así
	// que el teléfono no puede decir algo distinto de la campana. Sin poder leer
	// las preferencias no se empuja: callar de más es mejor que molestar a quien
	// pidió silencio.
	if prefsErr == nil && prefs.PushAllows(a.Kind) {
		PushToPhone(a.UserID, domain.PushMessage{
			ID: n.ID, Kind: n.Kind, Title: n.Title, Body: n.Body, Link: n.Link, Tag: n.GroupKey, OrgID: n.OrgID,
		}, PushOptions{})
	}
}

// notificationEvent: el evento del diario de un aviso ya guardado.
func notificationEvent(a domain.Aviso, n *domain.Notification) domain.UserEventInput {
	data := map[string]any{
		"notificationId": n.ID, "kind": n.Kind, "title": n.Title, "body": n.Body,
		"link": n.Link, "group": n.GroupKey, "label": n.GroupLabel, "via": n.Via,
		"sourceKey": a.SourceKey, "detail": a.Detail,
	}
	for k, v := range a.Extra {
		if _, taken := data[k]; !taken {
			data[k] = v
		}
	}
	return domain.UserEventInput{
		UserID: n.UserID, OrgID: n.OrgID, Type: domain.UserEventNotification, Mine: true,
		External: a.External, Data: data,
	}
}

func (s *NotificationService) Feed(userID, orgID string, limit int) (domain.NotificationFeed, error) {
	return s.repo.Feed(userID, orgID, limit)
}

func (s *NotificationService) Prefs(userID string) (domain.NotificationPrefs, error) {
	return s.repo.Prefs(userID)
}

func (s *NotificationService) SavePrefs(p domain.NotificationPrefs) error {
	return s.repo.SavePrefs(p)
}

func (s *NotificationService) MarkRead(userID string, ids []string) error {
	return s.repo.MarkRead(userID, ids)
}

// MarkReadGroup: toda una conversación de una vez. Ver el repositorio — existe
// porque el cliente sólo tiene los ids que le cupieron en la página.
func (s *NotificationService) MarkReadGroup(userID, orgID, group string) error {
	return s.repo.MarkReadGroup(userID, orgID, group)
}

func (s *NotificationService) MarkAllRead(userID, orgID string) error {
	return s.repo.MarkAllRead(userID, orgID)
}

// titleFor decide qué frase acaba escrita en la fila.
//
// Aparte y pura porque es lo único de todo esto que se puede probar sin una
// base de datos, y en este repositorio las pruebas que necesitan una se saltan
// en integración continua. Una regla que sólo se comprueba en la máquina de
// quien la escribió no está comprobada.
//
// La clave manda sobre el título ya escrito. Lo contrario —preferir `Title` si
// viene— haría que un sitio que pusiera los dos se tradujera o no según el
// orden en que alguien tocara el struct, que es la peor clase de regla.
func titleFor(a domain.Aviso, locale string) string {
	if a.TitleKey == "" {
		// Sin clave, el título es contenido: el nombre de un reporte, el de una
		// tarjeta. Eso no se traduce ni debe.
		return a.Title
	}
	return i18n.T(i18n.Resolve(locale), a.TitleKey, a.TitleArgs)
}
