package repository

import (
	"time"

	"github.com/google/uuid"
	"gorm.io/gorm"
	"gorm.io/gorm/clause"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

// AgentUsageRepository: las llamadas de los agentes y lo que enseñaron los
// hooks (ver domain.AgentCall).
type AgentUsageRepository struct{ db *gorm.DB }

func NewAgentUsageRepository(db *gorm.DB) *AgentUsageRepository { return &AgentUsageRepository{db: db} }

// RecordCall apunta una llamada. La misma `callID` otra vez —la siguiente
// petición de la misma herramienta— no suma.
func (r *AgentUsageRepository) RecordCall(userID, tool, callID, target string, meta domain.AgentCallMeta) error {
	tool, target = domain.NormalizeAgentTool(tool), domain.NormalizeAgentTarget(target)
	if userID == "" || tool == "" || callID == "" || len(callID) > 64 {
		return nil
	}
	return r.db.Clauses(clause.OnConflict{Columns: []clause.Column{{Name: "call_id"}}, DoNothing: true}).
		Create(&domain.AgentCall{
			ID:             uuid.NewString(),
			CallID:         callID,
			UserID:         userID,
			Tool:           tool,
			Target:         target,
			SkillVersion:   domain.NormalizeAgentSkillVersion(meta.SkillVersion),
			HarnessVersion: domain.NormalizeAgentHarnessVersion(meta.HarnessVersion),
			HarnessAgent:   domain.NormalizeAgentHarnessAgent(meta.HarnessAgent),
		}).Error
}

// RecordShown apunta lo que un hook enseñó, una fila por cosa, y poda lo
// viejo (aquí y no en cada llamada: un hook habla mucho menos).
func (r *AgentUsageRepository) RecordShown(userID string, req domain.AgentShownRequest) error {
	hook := domain.NormalizeAgentTool(req.Hook)
	if userID == "" || hook == "" {
		return nil
	}
	rows := []domain.AgentCall{}
	for i, t := range req.Targets {
		if i == domain.AgentShownMax {
			break
		}
		if t = domain.NormalizeAgentTarget(t); t != "" {
			rows = append(rows, domain.AgentCall{ID: uuid.NewString(), CallID: uuid.NewString(), UserID: userID,
				Tool: domain.AgentHookPrefix + hook, Target: t})
		}
	}
	if len(rows) > 0 {
		if err := r.db.Create(&rows).Error; err != nil {
			return err
		}
	}
	return r.db.Where("created_at < ?", time.Now().Add(-domain.AgentCallRetention)).Delete(&domain.AgentCall{}).Error
}

// Usage aggregates tool calls, provenance breakdowns, and hook open rates since filter.Since.
func (r *AgentUsageRepository) Usage(filter domain.AgentUsageFilter) (domain.AgentUsage, error) {
	out := domain.AgentUsage{
		Since:            filter.Since,
		Tools:            []domain.AgentToolUsage{},
		Shown:            []domain.AgentShownUsage{},
		BySkillVersion:   []domain.AgentSkillVersionUsage{},
		ByHarnessAgent:   []domain.AgentHarnessAgentUsage{},
		ByHarnessVersion: []domain.AgentHarnessVersionUsage{},
	}
	baseScope := func(q *gorm.DB, alias string) *gorm.DB {
		q = q.Where(alias+".created_at >= ?", filter.Since)
		if filter.UserID != "" {
			q = q.Where(alias+".user_id = ?", filter.UserID)
		}
		return q
	}
	// Coalesce NULL (pre-migration rows) and '' (older binaries) so both land in one bucket.
	callScope := func(q *gorm.DB, alias string) *gorm.DB {
		q = baseScope(q, alias).Where(alias+".tool NOT LIKE ?", domain.AgentHookPrefix+"%")
		if filter.SkillVersion != "" {
			q = q.Where("COALESCE("+alias+".skill_version, '') = ?", filter.SkillVersion)
		}
		if filter.HarnessVersion != "" {
			q = q.Where("COALESCE("+alias+".harness_version, '') = ?", filter.HarnessVersion)
		}
		if filter.HarnessAgent != "" {
			q = q.Where("COALESCE("+alias+".harness_agent, '') = ?", filter.HarnessAgent)
		}
		return q
	}
	if err := callScope(r.db.Table("agent_calls c"), "c").
		Select("c.tool, COUNT(*) AS calls, COUNT(DISTINCT c.user_id) AS users, MAX(c.created_at) AS last_at").
		Group("c.tool").Order("calls DESC, c.tool").Scan(&out.Tools).Error; err != nil {
		return out, err
	}
	if err := callScope(r.db.Table("agent_calls c"), "c").
		Select("COALESCE(c.skill_version, '') AS skill_version, COUNT(*) AS calls, COUNT(DISTINCT c.user_id) AS users, MAX(c.created_at) AS last_at").
		Group("COALESCE(c.skill_version, '')").Order("calls DESC, skill_version").Scan(&out.BySkillVersion).Error; err != nil {
		return out, err
	}
	if err := callScope(r.db.Table("agent_calls c"), "c").
		Select("COALESCE(c.harness_agent, '') AS harness_agent, COUNT(*) AS calls, COUNT(DISTINCT c.user_id) AS users, MAX(c.created_at) AS last_at").
		Group("COALESCE(c.harness_agent, '')").Order("calls DESC, harness_agent").Scan(&out.ByHarnessAgent).Error; err != nil {
		return out, err
	}
	if err := callScope(r.db.Table("agent_calls c"), "c").
		Select("COALESCE(c.harness_version, '') AS harness_version, COUNT(*) AS calls, COUNT(DISTINCT c.user_id) AS users, MAX(c.created_at) AS last_at").
		Group("COALESCE(c.harness_version, '')").Order("calls DESC, harness_version").Scan(&out.ByHarnessVersion).Error; err != nil {
		return out, err
	}

	if groupBy, ok := domain.NormalizeAgentUsageGroupBy(filter.GroupBy); ok && groupBy != "" {
		groups, err := r.usageGroups(callScope, groupBy, &out)
		if err != nil {
			return out, err
		}
		out.GroupBy = groupBy
		out.Groups = groups
	}

	// Abierto = la misma persona pidió ese mismo id o ref con una herramienta
	// (no otro hook) poco después de que se lo enseñaran.
	err := baseScope(r.db.Table("agent_calls s"), "s").
		Select(`substr(s.tool, ?) AS hook, COUNT(*) AS shown,
			COUNT(*) FILTER (WHERE EXISTS (
				SELECT 1 FROM agent_calls o
				WHERE o.user_id = s.user_id AND o.target = s.target AND o.tool NOT LIKE ?
				  AND o.created_at >= s.created_at AND o.created_at <= s.created_at + make_interval(secs => ?))) AS opened`,
			len(domain.AgentHookPrefix)+1, domain.AgentHookPrefix+"%", domain.AgentShownWindow.Seconds()).
		Where("s.tool LIKE ?", domain.AgentHookPrefix+"%").
		Group("s.tool").Order("shown DESC").Scan(&out.Shown).Error
	return out, err
}

func (r *AgentUsageRepository) usageGroups(
	callScope func(*gorm.DB, string) *gorm.DB,
	groupBy string,
	summary *domain.AgentUsage,
) ([]domain.AgentUsageGroup, error) {
	colMap := map[string]string{
		domain.AgentGroupSkillVersion:   "skill_version",
		domain.AgentGroupHarnessAgent:   "harness_agent",
		domain.AgentGroupHarnessVersion: "harness_version",
	}
	col := colMap[groupBy]
	type groupToolRow struct {
		GroupKey string    `gorm:"column:group_key"`
		Tool     string    `gorm:"column:tool"`
		Calls    int       `gorm:"column:calls"`
		Users    int       `gorm:"column:users"`
		LastAt   time.Time `gorm:"column:last_at"`
	}
	var rows []groupToolRow
	if err := callScope(r.db.Table("agent_calls c"), "c").
		Select("COALESCE(c."+col+", '') AS group_key, c.tool, COUNT(*) AS calls, COUNT(DISTINCT c.user_id) AS users, MAX(c.created_at) AS last_at").
		Group("COALESCE(c." + col + ", ''), c.tool").
		Order("group_key, calls DESC, c.tool").
		Scan(&rows).Error; err != nil {
		return nil, err
	}
	toolsByKey := map[string][]domain.AgentToolUsage{}
	for _, row := range rows {
		toolsByKey[row.GroupKey] = append(toolsByKey[row.GroupKey], domain.AgentToolUsage{
			Tool:   row.Tool,
			Calls:  row.Calls,
			Users:  row.Users,
			LastAt: row.LastAt,
		})
	}
	groups := []domain.AgentUsageGroup{}
	appendGroup := func(key string, calls, users int, lastAt time.Time) {
		tools := toolsByKey[key]
		if tools == nil {
			tools = []domain.AgentToolUsage{}
		}
		groups = append(groups, domain.AgentUsageGroup{
			Key:    key,
			Calls:  calls,
			Users:  users,
			LastAt: lastAt,
			Tools:  tools,
		})
	}
	switch groupBy {
	case domain.AgentGroupSkillVersion:
		for _, g := range summary.BySkillVersion {
			appendGroup(g.SkillVersion, g.Calls, g.Users, g.LastAt)
		}
	case domain.AgentGroupHarnessAgent:
		for _, g := range summary.ByHarnessAgent {
			appendGroup(g.HarnessAgent, g.Calls, g.Users, g.LastAt)
		}
	case domain.AgentGroupHarnessVersion:
		for _, g := range summary.ByHarnessVersion {
			appendGroup(g.HarnessVersion, g.Calls, g.Users, g.LastAt)
		}
	}
	return groups, nil
}
