package repository

import (
	"errors"
	"time"

	"github.com/google/uuid"
	"gorm.io/gorm"
	"gorm.io/gorm/clause"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

// El registro de puntos de una página y los hilos que cuelgan de cada uno
// (command-and-control-577, plan v2 D2, D4, D6 y D7).

var (
	ErrDocPointNotFound        = errors.New("doc point not found")
	ErrDocPointMessageNotFound = errors.New("doc point message not found")
)

// syncPagePoints pone el registro de la página al día con `body`, que es el
// cuerpo que acaba de quedar escrito. Va **dentro de la transacción del
// guardado** y, al revés que las secciones, un fallo tumba el guardado: un
// cuerpo con puntos que el registro no conoce dejaría responder a un punto que
// no existe, o retiraría uno con respuestas sin que nadie lo vea.
//
// Nunca borra: lo que ya no está queda retirado con su último texto, y lo que
// vuelve se des-retira. `targets` pone el destino oculto de los ids que nombra
// (una cadena vacía lo quita); quien llama ya comprobó que están en el cuerpo.
func syncPagePoints(tx *gorm.DB, p *domain.DocPage, body string, targets map[string]string) error {
	points, _ := domain.ParsePoints(body)
	now := time.Now().UTC()
	ids := make([]string, 0, len(points))
	for _, pt := range points {
		ids = append(ids, pt.ID)
		opts := pt.Options
		if opts == nil {
			opts = []string{}
		}
		row := domain.DocPagePoint{
			PageID: p.ID, PointID: pt.ID, DocID: p.DocID, Kind: pt.Kind, Options: opts,
			Text: pt.Text, Hash: pt.Hash, Status: domain.PointOpen, FirstSeenAt: now, UpdatedAt: now,
		}
		if err := tx.Clauses(clause.OnConflict{
			Columns: []clause.Column{{Name: "page_id"}, {Name: "point_id"}},
			DoUpdates: clause.Assignments(map[string]any{
				"kind": pt.Kind, "options": gorm.Expr("EXCLUDED.options"), "text": pt.Text,
				"hash": pt.Hash, "retired_at": nil, "updated_at": now,
			}),
		}).Create(&row).Error; err != nil {
			return err
		}
	}
	retire := tx.Model(&domain.DocPagePoint{}).Where("page_id = ? AND retired_at IS NULL", p.ID)
	if len(ids) > 0 {
		retire = retire.Where("point_id NOT IN ?", ids)
	}
	if err := retire.Updates(map[string]any{"retired_at": now, "updated_at": now}).Error; err != nil {
		return err
	}
	for id, target := range targets {
		var v any
		if target != "" {
			v = target
		}
		if err := tx.Model(&domain.DocPagePoint{}).Where("page_id = ? AND point_id = ?", p.ID, id).
			Update("target", v).Error; err != nil {
			return err
		}
	}
	return nil
}

// DocPointRepository: los puntos y sus mensajes.
type DocPointRepository struct{ db *gorm.DB }

func NewDocPointRepository(db *gorm.DB) *DocPointRepository { return &DocPointRepository{db: db} }

// Points: el registro de unas páginas, vivos y retirados.
func (r *DocPointRepository) Points(pageIDs []string) ([]domain.DocPagePoint, error) {
	out := []domain.DocPagePoint{}
	if len(pageIDs) == 0 {
		return out, nil
	}
	err := r.db.Where("page_id IN ?", pageIDs).Order("first_seen_at ASC, point_id ASC").Find(&out).Error
	return out, err
}

// Point: un punto del registro de una página, vivo o retirado.
func (r *DocPointRepository) Point(pageID, pointID string) (*domain.DocPagePoint, error) {
	var p domain.DocPagePoint
	err := r.db.Where("page_id = ? AND point_id = ?", pageID, pointID).First(&p).Error
	if errors.Is(err, gorm.ErrRecordNotFound) {
		return nil, ErrDocPointNotFound
	}
	return &p, err
}

// AddMessage guarda un mensaje con el siguiente `seq` de su documento.
//
// El número sale con la fila del documento bloqueada (`FOR UPDATE`) dentro de
// la misma transacción que la inserción: dos respuestas a la vez se ponen en
// fila, y la segunda ve confirmada la primera. Con un `bigserial` o un
// `max()+1` sin bloqueo, dos inserciones se confirman al revés o chocan, y
// quien ya leyó el 7 no vería nunca el 6.
//
// `check` corre con el bloqueo puesto, antes de insertar: es donde se cuentan
// los topes, que así no se pasan por dos respuestas que llegan juntas.
func (r *DocPointRepository) AddMessage(m *domain.DocPointMessage, check func(tx *gorm.DB) error) error {
	return r.db.Transaction(func(tx *gorm.DB) error {
		return addMessageTx(tx, m, check)
	})
}

func addMessageTx(tx *gorm.DB, m *domain.DocPointMessage, check func(tx *gorm.DB) error) error {
	var lock string
	if err := tx.Raw(`SELECT id FROM docs WHERE id = ? FOR UPDATE`, m.DocID).Scan(&lock).Error; err != nil {
		return err
	}
	if lock == "" {
		return ErrDocPageNotFound
	}
	if check != nil {
		if err := check(tx); err != nil {
			return err
		}
	}
	var seq int64
	if err := tx.Raw(`SELECT COALESCE(MAX(seq), 0) + 1 FROM doc_point_messages WHERE doc_id = ?`, m.DocID).
		Scan(&seq).Error; err != nil {
		return err
	}
	m.Seq = seq
	if m.ID == "" {
		m.ID = uuid.NewString()
	}
	if m.Kind == "" {
		m.Kind = domain.PointMsgMessage
	}
	if m.CreatedAt.IsZero() {
		m.CreatedAt = time.Now().UTC()
	}
	for i := range m.Files {
		f := &m.Files[i]
		if f.ID == "" {
			f.ID = uuid.NewString()
		}
		f.MessageID, f.DocID, f.ShareID, f.Position, f.CreatedAt = m.ID, m.DocID, m.ShareID, i, m.CreatedAt
	}
	return tx.Create(m).Error
}

// withFiles: los ficheros de cada mensaje, en su orden.
func withFiles(q *gorm.DB) *gorm.DB {
	return q.Preload("Files", func(db *gorm.DB) *gorm.DB { return db.Order("position ASC") })
}

// Messages: los mensajes de unas páginas de un documento, en orden de `seq`,
// con `seq > since`. Con `share`, sólo los de ese enlace y los del equipo
// (sin enlace): es lo que ve un enlace que sólo ve lo suyo (D9).
func (r *DocPointRepository) Messages(docID string, pageIDs []string, since int64, share *string) ([]domain.DocPointMessage, error) {
	out := []domain.DocPointMessage{}
	if len(pageIDs) == 0 {
		return out, nil
	}
	q := r.db.Where("doc_id = ? AND page_id IN ? AND seq > ?", docID, pageIDs, since)
	if share != nil {
		q = q.Where("(share_id = ? OR share_id IS NULL)", *share)
	}
	err := withFiles(q).Order("seq ASC").Find(&out).Error
	return out, err
}

// Cursor: el último `seq` del documento.
func (r *DocPointRepository) Cursor(docID string) (int64, error) {
	var n int64
	err := r.db.Raw(`SELECT COALESCE(MAX(seq), 0) FROM doc_point_messages WHERE doc_id = ?`, docID).Scan(&n).Error
	return n, err
}

// Message: un mensaje por su id.
func (r *DocPointRepository) Message(id string) (*domain.DocPointMessage, error) {
	var m domain.DocPointMessage
	err := withFiles(r.db).Where("id = ?", id).First(&m).Error
	if errors.Is(err, gorm.ErrRecordNotFound) {
		return nil, ErrDocPointMessageNotFound
	}
	return &m, err
}

// SetStatus cambia el estado de un punto y deja su línea en el hilo, en la
// misma transacción: el cambio avanza el cursor (D7), y así quien respondió ve
// «aplicado» en su siguiente sondeo.
func (r *DocPointRepository) SetStatus(pt *domain.DocPagePoint, orgID, status, note, sha, by, name string, viaAgent bool) (*domain.DocPointMessage, error) {
	now := time.Now().UTC()
	msg := &domain.DocPointMessage{
		OrgID: orgID, DocID: pt.DocID, PageID: pt.PageID, PointID: pt.PointID,
		Kind: domain.PointMsgStatus, Status: &status, AuthorUserID: &by, ViaAgent: viaAgent,
		PointHash: pt.Hash, NameAtTime: name, CreatedAt: now,
	}
	if note != "" {
		msg.Body = &note
	}
	err := r.db.Transaction(func(tx *gorm.DB) error {
		if err := tx.Model(&domain.DocPagePoint{}).
			Where("page_id = ? AND point_id = ?", pt.PageID, pt.PointID).
			Updates(map[string]any{
				"status": status, "status_note": note, "applied_sha": sha,
				"status_by": by, "status_at": now, "updated_at": now,
			}).Error; err != nil {
			return err
		}
		return addMessageTx(tx, msg, nil)
	})
	if err != nil {
		return nil, err
	}
	return msg, nil
}

// SetTarget pone (o quita, con "") el destino oculto de un punto.
func (r *DocPointRepository) SetTarget(pageID, pointID, target string) error {
	var v any
	if target != "" {
		v = target
	}
	return r.db.Model(&domain.DocPagePoint{}).Where("page_id = ? AND point_id = ?", pageID, pointID).
		Updates(map[string]any{"target": v, "updated_at": time.Now().UTC()}).Error
}

// FindResponder: quien responde por un enlace, por el hash de su llave.
func (r *DocPointRepository) FindResponder(shareID, keyHash string) (*domain.DocShareResponder, error) {
	var out domain.DocShareResponder
	err := r.db.Where("share_id = ? AND key_hash = ?", shareID, keyHash).First(&out).Error
	if errors.Is(err, gorm.ErrRecordNotFound) {
		return nil, nil
	}
	return &out, err
}

// UpsertResponder: quien responde, creado la primera vez, dentro de la
// transacción de su mensaje. `allowNew` lo dice el tope de responders.
func upsertResponderTx(tx *gorm.DB, shareID, keyHash, name string, now time.Time) (*domain.DocShareResponder, error) {
	var out domain.DocShareResponder
	err := tx.Where("share_id = ? AND key_hash = ?", shareID, keyHash).First(&out).Error
	if err == nil {
		tx.Model(&domain.DocShareResponder{}).Where("id = ?", out.ID).
			Updates(map[string]any{"name": name, "last_seen_at": now})
		out.Name = name
		return &out, nil
	}
	if !errors.Is(err, gorm.ErrRecordNotFound) {
		return nil, err
	}
	out = domain.DocShareResponder{
		ID: uuid.NewString(), ShareID: shareID, KeyHash: keyHash, Name: name, CreatedAt: now, LastSeenAt: now,
	}
	return &out, tx.Create(&out).Error
}

// ShareUsage: lo que lleva gastado un enlace, para los topes de por vida, y
// los ficheros de la última hora (del enlace y de una IP en él), que son el
// tope por hora que vale con varias réplicas.
type ShareUsage struct {
	Messages        int64
	Responders      int64
	Attachments     int64
	AttachmentBytes int64
	RecentFiles     int64
	RecentFilesIP   int64
}

// UsageWindow: desde cuándo cuentan los ficheros «recientes» y de qué IP.
type UsageWindow struct {
	Since  time.Time
	IPHash string
}

// Los ficheros cuentan de las dos formas: la columna vieja de un mensaje de
// antes de P13 y la tabla de ahora.
func shareUsageTx(tx *gorm.DB, shareID string, w UsageWindow) (ShareUsage, error) {
	var u ShareUsage
	err := tx.Raw(`SELECT
			(SELECT count(*) FROM doc_point_messages WHERE share_id = ?) AS messages,
			(SELECT count(*) FROM doc_share_responders WHERE share_id = ?) AS responders,
			(SELECT count(*) FROM doc_point_messages WHERE share_id = ? AND attachment_path IS NOT NULL)
				+ (SELECT count(*) FROM doc_point_message_files WHERE share_id = ?) AS attachments,
			(SELECT COALESCE(sum(attachment_bytes), 0) FROM doc_point_messages WHERE share_id = ?)
				+ (SELECT COALESCE(sum(bytes), 0) FROM doc_point_message_files WHERE share_id = ?) AS attachment_bytes,
			(SELECT count(*) FROM doc_point_message_files WHERE share_id = ? AND created_at > ?) AS recent_files,
			(SELECT count(*) FROM doc_point_message_files WHERE share_id = ? AND created_at > ? AND ip_hash = ?) AS recent_files_ip`,
		shareID, shareID, shareID, shareID, shareID, shareID, shareID, w.Since, shareID, w.Since, w.IPHash).Scan(&u).Error
	return u, err
}

func responderMessagesTx(tx *gorm.DB, responderID string) (int64, error) {
	var n int64
	err := tx.Model(&domain.DocPointMessage{}).Where("responder_id = ?", responderID).Count(&n).Error
	return n, err
}

// AddOutsideMessage: el mensaje de alguien de fuera, con quien responde creado
// o puesto al día, y los topes de por vida contados con el documento
// bloqueado. `caps` recibe lo gastado y dice si cabe.
func (r *DocPointRepository) AddOutsideMessage(
	m *domain.DocPointMessage, shareID, keyHash string, w UsageWindow,
	caps func(u ShareUsage, responderMsgs int64, newResponder bool) error,
) error {
	return r.db.Transaction(func(tx *gorm.DB) error {
		return addMessageTx(tx, m, func(tx *gorm.DB) error {
			u, err := shareUsageTx(tx, shareID, w)
			if err != nil {
				return err
			}
			n, newResponder, err := responderUsageTx(tx, shareID, keyHash)
			if err != nil {
				return err
			}
			if err := caps(u, n, newResponder); err != nil {
				return err
			}
			resp, err := upsertResponderTx(tx, shareID, keyHash, m.NameAtTime, m.CreatedAt)
			if err != nil {
				return err
			}
			m.ResponderID = &resp.ID
			return nil
		})
	})
}

func responderUsageTx(tx *gorm.DB, shareID, keyHash string) (msgs int64, newResponder bool, err error) {
	var existing domain.DocShareResponder
	if tx.Where("share_id = ? AND key_hash = ?", shareID, keyHash).First(&existing).Error != nil {
		return 0, true, nil
	}
	msgs, err = responderMessagesTx(tx, existing.ID)
	return msgs, false, err
}

// ShareUsage fuera de una transacción, con lo que lleva quien responde: para
// comprobar todos los topes antes de subir un fichero. La transacción de
// AddOutsideMessage los vuelve a contar con el documento bloqueado.
func (r *DocPointRepository) ShareUsage(shareID, keyHash string, w UsageWindow) (ShareUsage, int64, bool, error) {
	u, err := shareUsageTx(r.db, shareID, w)
	if err != nil {
		return u, 0, false, err
	}
	n, newResponder, err := responderUsageTx(r.db, shareID, keyHash)
	return u, n, newResponder, err
}

// CountsForShare: cuántos mensajes y cuántas personas lleva un enlace, y
// cuándo fue el último. Contado en la base.
func (r *DocPointRepository) CountsForShare(shareIDs []string) (map[string]domain.DocShareCounts, error) {
	out := map[string]domain.DocShareCounts{}
	if len(shareIDs) == 0 {
		return out, nil
	}
	var rows []struct {
		ShareID        string
		ResponseCount  int
		ResponderCount int
		LastResponseAt *time.Time
	}
	err := r.db.Raw(`SELECT share_id, count(*) AS response_count,
			count(DISTINCT responder_id) AS responder_count, max(created_at) AS last_response_at
		FROM doc_point_messages WHERE share_id IN ? GROUP BY share_id`, shareIDs).Scan(&rows).Error
	for _, r := range rows {
		out[r.ShareID] = domain.DocShareCounts{
			ResponseCount: r.ResponseCount, ResponderCount: r.ResponderCount, LastResponseAt: r.LastResponseAt,
		}
	}
	return out, err
}

// TaskWatchers: quien sigue una tarea de la organización.
func (r *DocPointRepository) TaskWatchers(orgID, taskID string) ([]string, error) {
	var out []string
	err := r.db.Raw(`SELECT w.user_id FROM item_watchers w JOIN items i ON i.id = w.item_id
		WHERE w.item_id = ? AND i.org_id = ?`, taskID, orgID).Scan(&out).Error
	return out, err
}

// TaskInOrg: si una tarea existe y es de la organización.
func (r *DocPointRepository) TaskInOrg(orgID, taskID string) (bool, error) {
	var n int64
	err := r.db.Raw(`SELECT count(*) FROM items WHERE id = ? AND org_id = ? AND deleted_at IS NULL`, taskID, orgID).
		Scan(&n).Error
	return n > 0, err
}

// HasUnread: si la persona tiene un aviso sin leer de ese grupo.
func (r *DocPointRepository) HasUnread(userID, group string) bool {
	var n int64
	r.db.Raw(`SELECT count(*) FROM notifications WHERE user_id = ? AND group_key = ? AND read_at IS NULL`,
		userID, group).Scan(&n)
	return n > 0
}

// AnsweredPointHashes: el hash de cada punto de la página que ya tiene algún
// mensaje de fuera.
func (r *DocRepository) AnsweredPointHashes(pageID string) (map[string]string, error) {
	var rows []struct{ PointID, Hash string }
	err := r.db.Raw(`SELECT p.point_id, p.hash FROM doc_page_points p
		WHERE p.page_id = ? AND EXISTS (SELECT 1 FROM doc_point_messages m
			WHERE m.page_id = p.page_id AND m.point_id = p.point_id AND m.responder_id IS NOT NULL)`, pageID).
		Scan(&rows).Error
	out := make(map[string]string, len(rows))
	for _, r := range rows {
		out[r.PointID] = r.Hash
	}
	return out, err
}

// Audiences: la audiencia de cada enlace del documento, para decir de dónde
// viene cada mensaje de fuera.
func (r *DocPointRepository) Audiences(docID string) (map[string]string, error) {
	var rows []struct{ ID, Audience string }
	err := r.db.Raw(`SELECT id, audience FROM doc_shares WHERE doc_id = ?`, docID).Scan(&rows).Error
	out := make(map[string]string, len(rows))
	for _, row := range rows {
		out[row.ID] = row.Audience
	}
	return out, err
}
