package repository

import (
	"errors"
	"time"

	"github.com/google/uuid"
	"gorm.io/gorm"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

var (
	ErrConversationNotFound = errors.New("conversation not found")
	ErrDMMessageNotFound    = errors.New("message not found")
	// ErrNotColleagues: the two people don't share the organization the
	// conversation would belong to.
	ErrNotColleagues = errors.New("you don't share an organization with that person")
)

type DMRepository struct {
	db *gorm.DB
}

// Reactions: las reacciones, con la misma conexión. Ver reaction.go.
func (r *DMRepository) Reactions() *ReactionRepository { return NewReactionRepository(r.db) }

func NewDMRepository(db *gorm.DB) *DMRepository { return &DMRepository{db: db} }

// OpenWith finds or creates the conversation between two people in one org.
//
// Both directions land on the same row because the pair is stored sorted and
// the unique index is on the sorted triple. Two people opening a thread with
// each other at the same moment is a real race — the insert can lose it — so a
// conflict is answered by reading the winner's row rather than by failing.
func (r *DMRepository) OpenWith(orgID, userID, otherID string) (*domain.DMConversation, error) {
	if orgID == "" || userID == "" || otherID == "" || userID == otherID {
		return nil, ErrConversationNotFound
	}
	// Both must be in this organization. Checked here and not only at the
	// handler because this is the door every write goes through.
	var members int64
	if err := r.db.Raw(`
		SELECT COUNT(*) FROM org_memberships WHERE org_id = ? AND user_id IN ?
	`, orgID, []string{userID, otherID}).Scan(&members).Error; err != nil {
		return nil, err
	}
	if members < 2 {
		return nil, ErrNotColleagues
	}

	pair := domain.NewDMPair(orgID, userID, otherID)
	var c domain.DMConversation
	err := r.db.Where("org_id = ? AND user_lo_id = ? AND user_hi_id = ?", orgID, pair.UserLoID, pair.UserHiID).First(&c).Error
	if err == nil {
		return &c, nil
	}
	if !errors.Is(err, gorm.ErrRecordNotFound) {
		return nil, err
	}

	c = *pair
	c.ID = uuid.NewString()
	if err := r.db.Create(&c).Error; err != nil {
		// Lost the race: somebody created it between the read and the write.
		var existing domain.DMConversation
		if e := r.db.Where("org_id = ? AND user_lo_id = ? AND user_hi_id = ?", orgID, pair.UserLoID, pair.UserHiID).
			First(&existing).Error; e == nil {
			return &existing, nil
		}
		return nil, err
	}
	return &c, nil
}

func (r *DMRepository) FindConversation(id string) (*domain.DMConversation, error) {
	c, err := r.findRow(id)
	if err != nil {
		return nil, err
	}
	if c.Kind == domain.DMKindGroup {
		if c.Members, err = liveGroupMembers(r.db, c); err != nil {
			return nil, err
		}
	}
	return c, nil
}

// findRow is the conversation without the members of a group.
func (r *DMRepository) findRow(id string) (*domain.DMConversation, error) {
	var c domain.DMConversation
	if err := r.db.First(&c, "id = ?", id).Error; err != nil {
		if errors.Is(err, gorm.ErrRecordNotFound) {
			return nil, ErrConversationNotFound
		}
		return nil, err
	}
	return &c, nil
}

// List returns a page of a conversation, oldest-first for rendering.
//
// `since` is what DMConversation.Since answered for the reader: nothing older
// comes back, and a quote of something older comes back as gone.
//
// Same shape as the channel read, including spelling out `deleted_at IS NULL`:
// Table() names its table as a string to join the quoted reply, opting out of
// GORM's soft-delete scope silently — the omission that once left withdrawn
// comments on screen.
func (r *DMRepository) List(conversationID string, since, before time.Time, limit int) ([]domain.DMMessageResponse, error) {
	return r.Page(conversationID, domain.DMPage{Since: since, Before: before, Limit: limit})
}

// Page is List with everything that can be asked. Con Tombstones, un mensaje
// retirado vuelve como lápida en su sitio: sin cuerpo, con `withdrawnAt` y si
// lo escribió un agente (command-and-control-548).
func (r *DMRepository) Page(conversationID string, p domain.DMPage) ([]domain.DMMessageResponse, error) {
	since, before, limit := p.Since, p.Before, p.Limit
	if limit <= 0 || limit > 200 {
		limit = 50
	}
	q := r.db.Table("dm_messages m").
		Select(`m.id, m.conversation_id, m.author_user_id,
			COALESCE((SELECT `+nombreVisible+` FROM users WHERE id = m.author_user_id), '') AS author_name,
			m.via, COALESCE(m.agent_name, '') AS agent_name, CASE WHEN m.deleted_at IS NULL THEN m.body ELSE '' END AS body,
			m.deleted_at AS withdrawn_at, (m.deleted_at IS NOT NULL AND m.created_via = 'mcp') AS withdrawn_by_agent,
			m.created_at, m.updated_at, m.kind, m.event,
			m.reply_to_id, COALESCE((SELECT `+nombreVisible+` FROM users WHERE id = r.author_user_id), '') AS reply_author, COALESCE(r.agent_name, '') AS reply_agent_name,
			COALESCE(LEFT(r.body, 400),'') AS reply_body, (r.id IS NULL OR r.deleted_at IS NOT NULL OR r.created_at < ?) AS reply_withdrawn`, since).
		// La cita: lo que se contesta, leído ahora y no copiado al escribir.
		// Ver domain/reply.go.
		Joins("LEFT JOIN dm_messages r ON r.id = m.reply_to_id").
		Where("m.conversation_id = ?", conversationID)
	if !p.Tombstones {
		q = q.Where("m.deleted_at IS NULL")
	}
	if p.NoSystemLines {
		q = q.Where("m.kind <> ?", domain.DMLineSystem)
	}
	if !since.IsZero() {
		q = q.Where("m.created_at >= ?", since)
	}
	if !before.IsZero() {
		q = q.Where("m.created_at < ?", before)
	}

	out := []domain.DMMessageResponse{}
	if err := q.Order("m.created_at DESC").Limit(limit).Scan(&out).Error; err != nil {
		return nil, err
	}
	for i := range out {
		out[i].Quotes()
	}
	for i, j := 0, len(out)-1; i < j; i, j = i+1, j-1 {
		out[i], out[j] = out[j], out[i]
	}
	return out, nil
}

// Nombre de quien escribe, para que el aviso diga de quién es.
//
// El título era «New direct message» a secas: con tres conversaciones abiertas,
// tres filas idénticas y ninguna forma de saber a cuál entrar. El nombre no es
// contenido —quién te escribe se ve igual en la lista de conversaciones— así
// que ponerlo no toca la decisión de dejar el cuerpo fuera.
func (r *DMRepository) NombreDe(userID string) string {
	var nombre string
	r.db.Raw(`SELECT `+nombreVisible+` FROM users WHERE id = ?`, userID).Scan(&nombre)
	return nombre
}

func (r *DMRepository) Create(m *domain.DMMessage) error { return r.db.Create(m).Error }

func (r *DMRepository) Find(id string) (*domain.DMMessage, error) {
	var m domain.DMMessage
	if err := r.db.First(&m, "id = ?", id).Error; err != nil {
		if errors.Is(err, gorm.ErrRecordNotFound) {
			return nil, ErrDMMessageNotFound
		}
		return nil, err
	}
	return &m, nil
}

func (r *DMRepository) UpdateBody(id, body string) error {
	return r.db.Model(&domain.DMMessage{}).Where("id = ?", id).Update("body", body).Error
}

// Rewrite es lo que hace una persona al corregir: el texto nuevo y por dónde
// entró. La marca es la de quien escribió **el texto que queda**: corregido
// por un agente se lee «vía agente», y corregido a mano deja de leerse así
// (command-and-control-547).
func (r *DMRepository) Rewrite(id, body, via string) error {
	return r.db.Model(&domain.DMMessage{}).Where("id = ?", id).
		Updates(map[string]any{"body": body, "via": domain.NormalizeVia(via)}).Error
}

func (r *DMRepository) Withdraw(id string) error {
	return r.db.Delete(&domain.DMMessage{}, "id = ?", id).Error
}

func (r *DMRepository) MarkRead(conversationID, userID string) error {
	return r.db.Exec(`
		INSERT INTO dm_reads (conversation_id, user_id, last_read_at)
		VALUES (?, ?, now())
		ON CONFLICT (conversation_id, user_id) DO UPDATE SET last_read_at = now()`,
		conversationID, userID).Error
}

// Conversations lists somebody's threads with their unread counts, in one query
// rather than one per thread.
//
// Scoped by the pair columns, which is what makes this safe: a conversation
// somebody is not part of cannot appear here at all, whatever their role.
func (r *DMRepository) Conversations(userID string, orgIDs []string) ([]domain.DMSummary, error) {
	out := []domain.DMSummary{}
	if userID == "" || len(orgIDs) == 0 {
		return out, nil
	}
	err := r.db.Raw(`
		SELECT c.id AS conversation_id, c.org_id,
		       CASE WHEN c.user_lo_id = ? THEN c.user_hi_id ELSE c.user_lo_id END AS user_id,
		       COALESCE(u.username,'') AS username,
		       COALESCE((SELECT `+nombreVisible+` FROM users WHERE id = u.id), '') AS name,
		       u.last_seen_at,
		       COALESCE(SUM(CASE
		            WHEN m.id IS NOT NULL
		             AND m.author_user_id <> ?
		             AND (r.last_read_at IS NULL OR m.created_at > r.last_read_at)
		            THEN 1 ELSE 0 END), 0) AS unread,
		       MAX(m.created_at) AS last_message_at,
		       (SELECT LEFT(l.body, 200) FROM dm_messages l
		         WHERE l.conversation_id = c.id AND l.deleted_at IS NULL
		         ORDER BY l.created_at DESC LIMIT 1) AS last_body,
		       (SELECT l.author_user_id FROM dm_messages l
		         WHERE l.conversation_id = c.id AND l.deleted_at IS NULL
		         ORDER BY l.created_at DESC LIMIT 1) AS last_author_id,
		       (SELECT o.last_read_at FROM dm_reads o
		         WHERE o.conversation_id = c.id
		           AND o.user_id = CASE WHEN c.user_lo_id = ? THEN c.user_hi_id ELSE c.user_lo_id END) AS other_read_at
		FROM dm_conversations c
		LEFT JOIN dm_messages m ON m.conversation_id = c.id AND m.deleted_at IS NULL
		LEFT JOIN dm_reads r ON r.conversation_id = c.id AND r.user_id = ?
		LEFT JOIN users u ON u.id = CASE WHEN c.user_lo_id = ? THEN c.user_hi_id ELSE c.user_lo_id END
		WHERE (c.user_lo_id = ? OR c.user_hi_id = ?) AND c.org_id IN ?
		GROUP BY c.id, c.org_id, u.id, u.username, u.last_seen_at
		ORDER BY MAX(m.created_at) DESC NULLS LAST
	`, userID, userID, userID, userID, userID, userID, userID, orgIDs).Scan(&out).Error
	return out, err
}

// ErrDMAttachmentNotFound: no existe ese adjunto.
var ErrDMAttachmentNotFound = errors.New("dm attachment not found")

func (r *DMRepository) AddAttachment(a *domain.DMAttachment) error {
	return r.db.Create(a).Error
}

func (r *DMRepository) FindAttachment(id string) (*domain.DMAttachment, error) {
	var a domain.DMAttachment
	if err := r.db.First(&a, "id = ?", id).Error; err != nil {
		if errors.Is(err, gorm.ErrRecordNotFound) {
			return nil, ErrDMAttachmentNotFound
		}
		return nil, err
	}
	return &a, nil
}
