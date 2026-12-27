package repository

import (
	"errors"
	"strings"
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/jackc/pgx/v5/pgconn"
	"gorm.io/gorm"
	"gorm.io/gorm/clause"
)

var ErrClientNotFound = errors.New("client-not-found")

// withoutClientTable: sin la tabla no puede haber ninguna cuenta de cliente.
// Cualquier otro fallo se trata como fallo, y quien pregunta niega.
func withoutClientTable(err error) bool {
	var pg *pgconn.PgError
	return errors.As(err, &pg) && pg.Code == "42P01" && strings.Contains(pg.Message, "client_grants")
}

// IsClientRestricted: la cuenta no pertenece a ninguna organización y es de
// cliente, porque nació así o porque tiene un espacio asignado. Se lee de la
// base cada vez: quitar un espacio vale para la petición siguiente.
func IsClientRestricted(db *gorm.DB, userID string) (bool, error) {
	var restricted bool
	err := db.Raw(`
		SELECT EXISTS (SELECT 1 FROM client_grants WHERE user_id = ?
			AND ((revoked_at IS NULL AND pending_email = '') OR created_account))
		   AND NOT EXISTS (SELECT 1 FROM org_memberships WHERE user_id = ?)
	`, userID, userID).Scan(&restricted).Error
	if withoutClientTable(err) {
		return false, nil
	}
	return restricted, err
}

type ClientAccessRepository struct{ db *gorm.DB }

func NewClientAccessRepository(db *gorm.DB) *ClientAccessRepository {
	return &ClientAccessRepository{db: db}
}

// AssignableSpaces cuenta cuántos de esos espacios son de la organización y se
// pueden dar a un cliente: la sala general no.
func (r *ClientAccessRepository) AssignableSpaces(orgID string, spaceIDs []string) (int64, error) {
	var n int64
	err := r.db.Model(&domain.TaskSpace{}).
		Where("org_id = ? AND id IN ? AND COALESCE(kind, '') = ''", orgID, spaceIDs).Count(&n).Error
	return n, err
}

// SetSpaces deja a la cuenta exactamente con esos espacios en la organización.
func (r *ClientAccessRepository) SetSpaces(orgID, userID, byID string, spaceIDs []string, createdAccount bool, pendingEmail string) error {
	return r.db.Transaction(func(tx *gorm.DB) error {
		q := tx.Model(&domain.ClientGrant{}).Where("org_id = ? AND user_id = ? AND revoked_at IS NULL", orgID, userID)
		if len(spaceIDs) > 0 {
			q = q.Where("space_id NOT IN ?", spaceIDs)
		}
		if err := q.Update("revoked_at", time.Now()).Error; err != nil {
			return err
		}
		for _, id := range spaceIDs {
			g := domain.ClientGrant{UserID: userID, SpaceID: id, OrgID: orgID, CreatedByUserID: byID, CreatedAccount: createdAccount, PendingEmail: pendingEmail}
			if err := tx.Clauses(clause.OnConflict{
				Columns: []clause.Column{{Name: "user_id"}, {Name: "space_id"}},
				// La que ya valía sigue valiendo; la que vuelve o seguía a la
				// espera, según el correo de hoy.
				DoUpdates: clause.Assignments(map[string]any{
					"revoked_at": nil,
					"pending_email": gorm.Expr(`CASE WHEN client_grants.revoked_at IS NULL AND client_grants.pending_email = ''
						THEN '' ELSE excluded.pending_email END`),
				}),
			}).Create(&g).Error; err != nil {
				return err
			}
		}
		return nil
	})
}

// RevokeClientGrants quita los espacios de una cuenta en una organización.
func RevokeClientGrants(db *gorm.DB, orgID, userID string) error {
	err := db.Model(&domain.ClientGrant{}).
		Where("org_id = ? AND user_id = ? AND revoked_at IS NULL", orgID, userID).
		Update("revoked_at", time.Now()).Error
	if withoutClientTable(err) {
		return nil
	}
	return err
}

// CreatedHere: si la cuenta nació como cliente de esta organización y aún
// tiene aquí una concesión que vale.
func (r *ClientAccessRepository) CreatedHere(orgID, userID string) (bool, error) {
	var n int64
	err := r.db.Model(&domain.ClientGrant{}).
		Where("org_id = ? AND user_id = ? AND created_account AND revoked_at IS NULL AND pending_email = ''", orgID, userID).
		Count(&n).Error
	return n > 0, err
}

// RevokeInvitations retira las invitaciones de miembro que sigan pendientes.
func (r *ClientAccessRepository) RevokeInvitations(orgID, userID string) error {
	return r.db.Model(&domain.OrgInvitation{}).
		Where("org_id = ? AND invited_user_id = ? AND status = ?", orgID, userID, domain.InvitePending).
		Update("status", domain.InviteRevoked).Error
}

// GrantedSpaces: los espacios de la organización que la cuenta ve hoy.
func (r *ClientAccessRepository) GrantedSpaces(orgID, userID string) ([]string, error) {
	var ids []string
	err := r.db.Model(&domain.ClientGrant{}).
		Where("org_id = ? AND user_id = ? AND revoked_at IS NULL", orgID, userID).Pluck("space_id", &ids).Error
	return ids, err
}

// LeftForClient: organizaciones en las que la cuenta tiene concesión, viva o
// no, y no membresía. Una sesión que todavía las nombre como suyas es vieja.
func LeftForClient(db *gorm.DB, userID string) ([]string, error) {
	var ids []string
	err := db.Raw(`
		SELECT DISTINCT g.org_id FROM client_grants g
		WHERE g.user_id = ? AND NOT EXISTS (
			SELECT 1 FROM org_memberships m WHERE m.user_id = g.user_id AND m.org_id = g.org_id)
	`, userID).Scan(&ids).Error
	if withoutClientTable(err) {
		return nil, nil
	}
	return ids, err
}

func (r *ClientAccessRepository) HasGrants(orgID, userID string) (bool, error) {
	var n int64
	err := r.db.Model(&domain.ClientGrant{}).
		Where("org_id = ? AND user_id = ? AND revoked_at IS NULL", orgID, userID).Count(&n).Error
	return n > 0, err
}

func (r *ClientAccessRepository) ListForOrg(orgID string) ([]domain.OrgClient, error) {
	var rows []struct {
		UserID, Name, Email, SpaceID string
		Pending, Awaiting            bool
	}
	err := r.db.Raw(`
		SELECT g.user_id, u.name, u.email, u.setup_pending AS pending, g.space_id, g.pending_email <> '' AS awaiting
		FROM client_grants g
		JOIN users u ON u.id = g.user_id
		WHERE g.org_id = ? AND g.revoked_at IS NULL
		ORDER BY u.email, g.space_id
	`, orgID).Scan(&rows).Error
	if err != nil {
		return nil, err
	}
	out := []domain.OrgClient{}
	for _, row := range rows {
		if len(out) == 0 || out[len(out)-1].UserID != row.UserID {
			out = append(out, domain.OrgClient{UserID: row.UserID, Name: row.Name, Email: row.Email, Pending: row.Pending})
		}
		c := &out[len(out)-1]
		c.SpaceIDs = append(c.SpaceIDs, row.SpaceID)
		c.AwaitingConfirmation = c.AwaitingConfirmation || (row.Awaiting && !row.Pending)
	}
	return out, nil
}

func (r *ClientAccessRepository) Spaces(userID string) ([]domain.ClientSpace, error) {
	out := []domain.ClientSpace{}
	err := r.db.Raw(`
		SELECT s.id, s.name, s.color, o.name AS org_name
		FROM client_grants g
		JOIN task_spaces s ON s.id = g.space_id AND s.org_id = g.org_id
		JOIN organizations o ON o.id = g.org_id
		WHERE g.user_id = ? AND g.revoked_at IS NULL AND g.pending_email = ''
		ORDER BY o.name, s.name
	`, userID).Scan(&out).Error
	return out, err
}

// visibleItems es la única definición de lo que un cliente ve: fichas públicas,
// de un espacio concedido, y del canal que ese espacio o su lista tienen atado
// —una ficha de otro canal arrastrada aquí no se ve—.
func (r *ClientAccessRepository) visibleItems(userID, spaceID string) *gorm.DB {
	return r.db.Table("items i").
		Joins("JOIN client_grants g ON g.space_id = i.space_id AND g.org_id = i.org_id AND g.user_id = ? AND g.revoked_at IS NULL AND g.pending_email = ''", userID).
		Joins("JOIN task_spaces s ON s.id = i.space_id AND s.org_id = i.org_id").
		Joins("JOIN task_lists l ON l.id = i.list_id AND l.space_id = i.space_id").
		Joins("JOIN report_projects p ON p.id = i.project_id AND p.org_id = i.org_id AND p.is_active").
		Where("i.space_id = ? AND i.deleted_at IS NULL AND i.visibility = ?", spaceID, domain.VisibilityPublic).
		Where(`(COALESCE(NULLIF(l.project_id, ''), NULLIF(s.project_id, '')) = i.project_id
			OR (COALESCE(NULLIF(l.project_id, ''), NULLIF(s.project_id, '')) IS NULL AND p.list_id = i.list_id))`)
}

const clientItemColumns = "i.id, i.title, i.status, i.created_at, i.updated_at, i.seq, p.slug"

// Items lista lo visible. La búsqueda compara contra el texto ya tapado, el
// mismo que pinta el detalle: contra el crudo, acertar o no una palabra
// contaría lo que se le tapa. Por eso filtra aquí y no en SQL.
func (r *ClientAccessRepository) Items(userID, spaceID, query string, limit, offset int) (*domain.ClientItemList, error) {
	out := &domain.ClientItemList{Items: []domain.ClientItem{}, Limit: limit, Offset: offset}
	db := r.visibleItems(userID, spaceID)
	if query != "" {
		ids, err := r.matching(userID, spaceID, query)
		if err != nil || len(ids) == 0 {
			return out, err
		}
		db = db.Where("i.id IN ?", ids)
	}
	db = db.Session(&gorm.Session{})
	if err := db.Count(&out.Total).Error; err != nil {
		return nil, err
	}
	err := db.Select(clientItemColumns).Order("i.updated_at DESC, i.id").
		Limit(limit).Offset(offset).Scan(&out.Items).Error
	return out, err
}

func (r *ClientAccessRepository) matching(userID, spaceID, query string) ([]string, error) {
	var texts []struct{ ID, Title, Body string }
	err := r.visibleItems(userID, spaceID).Select("i.id, i.title, i.description AS body").Scan(&texts).Error
	if err != nil {
		return nil, err
	}
	comments := texts[:0:0]
	err = r.db.Table("item_comments c").Select("c.item_id AS id, c.body").
		Where("c.item_id IN (?) AND c.kind = ? AND c.visibility = ? AND c.deleted_at IS NULL",
			r.visibleItems(userID, spaceID).Select("i.id"), domain.CommentKindUser, domain.VisibilityPublic).
		Scan(&comments).Error
	if err != nil {
		return nil, err
	}
	needle := strings.ToLower(query)
	has := func(text string) bool { return strings.Contains(strings.ToLower(text), needle) }
	var ids []string
	for _, t := range append(texts, comments...) {
		if has(t.Title) || has(domain.RedactInternalDocLinks(t.Body)) {
			ids = append(ids, t.ID)
		}
	}
	return ids, nil
}

// Item devuelve la ficha y su descripción, o ErrReportNotFound si no la ve.
func (r *ClientAccessRepository) Item(userID, spaceID, itemID string) (*domain.ClientItem, string, string, error) {
	var rows []struct {
		domain.ClientItem `gorm:"embedded"`
		Description       string
		ProjectID         string
	}
	err := r.visibleItems(userID, spaceID).Where("i.id = ?", itemID).
		Select(clientItemColumns + ", i.description, i.project_id").Scan(&rows).Error
	if err != nil {
		return nil, "", "", err
	}
	if len(rows) == 0 {
		return nil, "", "", ErrReportNotFound
	}
	return &rows[0].ClientItem, rows[0].Description, rows[0].ProjectID, nil
}

// Comments: los mensajes públicos y no retirados. Las líneas de sistema no van:
// nombran a quién se le asignó.
func (r *ClientAccessRepository) Comments(userID, itemID string) ([]domain.ClientComment, error) {
	var rows []struct {
		ID, Body, TeamName, ExternalName, ExternalID, ReporterName string
		FromTeam                                                   bool
		CreatedAt                                                  time.Time
	}
	err := r.db.Raw(`
		SELECT c.id, c.body, c.created_at,
		       c.author_user_id IS NOT NULL AS from_team,
		       COALESCE((SELECT `+nombreVisible+` FROM users WHERE id = c.author_user_id), '') AS team_name,
		       COALESCE(c.author_external_name, '') AS external_name,
		       COALESCE(c.author_external_id, '') AS external_id,
		       COALESCE(i.reporter_name, '') AS reporter_name
		FROM item_comments c
		JOIN items i ON i.id = c.item_id
		WHERE c.item_id = ? AND c.kind = ? AND c.visibility = ? AND c.deleted_at IS NULL
		ORDER BY c.created_at, c.id
	`, itemID, domain.CommentKindUser, domain.VisibilityPublic).Scan(&rows).Error
	if err != nil {
		return nil, err
	}
	out := make([]domain.ClientComment, 0, len(rows))
	for _, row := range rows {
		c := domain.ClientComment{ID: row.ID, Author: "client", Body: row.Body, CreatedAt: row.CreatedAt, Images: []domain.ClientImage{}}
		switch {
		case row.FromTeam:
			c.Author, c.AuthorName = "team", row.TeamName
		case row.ExternalName != "" || row.ExternalID != "":
			c.AuthorName, c.Mine = row.ExternalName, row.ExternalID == userID
		default:
			c.AuthorName = row.ReporterName
		}
		out = append(out, c)
	}
	return out, nil
}
