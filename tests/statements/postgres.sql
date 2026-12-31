-- find_published
select "content_entries"."id", "content_entries"."type", "content_entries"."title", "content_entries"."slug", "content_entries"."public_slug", "content_entries"."body", "content_entries"."excerpt", "content_entries"."status", "content_entries"."trashed_status", "content_entries"."author_id", "content_entries"."parent_id", "content_entries"."menu_order", "content_entries"."featured_media", "content_entries"."published_at", "content_entries"."month", "content_entries"."created_at", "content_entries"."updated_at" from "content_entries" where (type::text = 'post')
and (status::text = 'publish')
and ((status::text = 'draft')
or (status::text = 'pending')
or (status::text = 'publish')
or (status::text = 'trash'))
and ("content_entries"."trashed_status" is null
or (trashed_status::text = 'draft')
or (trashed_status::text = 'pending')
or (trashed_status::text = 'publish')
or (trashed_status::text = 'trash'))
and (not (status::text = 'publish')
or "content_entries"."public_slug" is not null)
and ((published_at is not null
and (published_at >= '1000-01-01T00:00:00Z') is true
and published_at <= '9999-12-30T00:00:00Z'))
and ((created_at is not null
and (created_at >= '1000-01-01T00:00:00Z') is true
and created_at <= '9999-12-30T00:00:00Z'))
and ((updated_at is not null
and (updated_at >= '1000-01-01T00:00:00Z') is true
and updated_at <= '9999-12-30T00:00:00Z'))
and "content_entries"."published_at" <= $1
and "content_entries"."public_slug" = $2

-- published
select "content_entries"."id", "content_entries"."type", "content_entries"."title", "content_entries"."slug", "content_entries"."public_slug", "content_entries"."body", "content_entries"."excerpt", "content_entries"."status", "content_entries"."trashed_status", "content_entries"."author_id", "content_entries"."parent_id", "content_entries"."menu_order", "content_entries"."featured_media", "content_entries"."published_at", "content_entries"."month", "content_entries"."created_at", "content_entries"."updated_at" from "content_entries" where (type::text = 'page')
and (status::text = 'publish')
and ((status::text = 'draft')
or (status::text = 'pending')
or (status::text = 'publish')
or (status::text = 'trash'))
and ("content_entries"."trashed_status" is null
or (trashed_status::text = 'draft')
or (trashed_status::text = 'pending')
or (trashed_status::text = 'publish')
or (trashed_status::text = 'trash'))
and (not (status::text = 'publish')
or "content_entries"."public_slug" is not null)
and ((published_at is not null
and (published_at >= '1000-01-01T00:00:00Z') is true
and published_at <= '9999-12-30T00:00:00Z'))
and ((created_at is not null
and (created_at >= '1000-01-01T00:00:00Z') is true
and created_at <= '9999-12-30T00:00:00Z'))
and ((updated_at is not null
and (updated_at >= '1000-01-01T00:00:00Z') is true
and updated_at <= '9999-12-30T00:00:00Z'))
and "content_entries"."published_at" <= $1 order by "content_entries"."published_at" desc, "content_entries"."id" desc limit 10

-- published, further on
select "content_entries"."id", "content_entries"."type", "content_entries"."title", "content_entries"."slug", "content_entries"."public_slug", "content_entries"."body", "content_entries"."excerpt", "content_entries"."status", "content_entries"."trashed_status", "content_entries"."author_id", "content_entries"."parent_id", "content_entries"."menu_order", "content_entries"."featured_media", "content_entries"."published_at", "content_entries"."month", "content_entries"."created_at", "content_entries"."updated_at" from "content_entries" where "content_entries"."type" = $1
and "type"::text like $2
and "status" = $3
and "status"::text like $4
and (("status" = $5
and "status"::text like $6)
or ("status" = $7
and "status"::text like $8)
or ("status" = $9
and "status"::text like $10)
or ("status" = $11
and "status"::text like $12))
and ("content_entries"."trashed_status" is null
or ("trashed_status" = $13
and "trashed_status"::text like $14)
or ("trashed_status" = $15
and "trashed_status"::text like $16)
or ("trashed_status" = $17
and "trashed_status"::text like $18)
or ("trashed_status" = $19
and "trashed_status"::text like $20))
and (not ("status" = $21
and "status"::text like $22)
or "content_entries"."public_slug" is not null)
and "published_at" is not null
and "published_at" >= $23
and "published_at" <= $24
and "created_at" is not null
and "created_at" >= $25
and "created_at" <= $26
and "updated_at" is not null
and "updated_at" >= $27
and "updated_at" <= $28
and "content_entries"."published_at" <= $29 order by "content_entries"."published_at" desc, "content_entries"."id" desc limit 10 offset 20

-- published, in a category
select "id", "type", "title", "slug", "public_slug", "excerpt", "status", "trashed_status", "author_id", "parent_id", "menu_order", "featured_media", "published_at", "month", "created_at", "updated_at", "body" from (with content_few (entry_id, term) as ((select "links"."taggable_id" as "entry_id", 0 as "term" from (select "branch"."tag_id" from (with recursive branch (tag_id, step) as (select top.tag_id, 1 from content_terms top join tags on tags.id = top.tag_id where top.kind = $1
and top.slug = $2
and tags.type = $3
union all
select below.tag_id, branch.step + 1 from content_terms below join branch on below.parent_id = branch.tag_id join tags on tags.id = below.tag_id where branch.step < $4
and tags.type = $5) select tag_id from branch) branch) as "terms" cross join lateral (select "taggables"."taggable_id" from "taggables" where "taggables"."taggable_type" = $6
and "taggables"."tag_id" = "terms"."tag_id" offset 0) links limit 101)) ((select "content_entries"."id" as "entry_id" from (select distinct "entry_id" from "content_few" where term = 0) few cross join lateral (select * from content_entries where id = few.entry_id offset 0) content_entries where (type::text = 'post')
and (status::text = 'publish')
and ((status::text = 'draft')
or (status::text = 'pending')
or (status::text = 'publish')
or (status::text = 'trash'))
and ("content_entries"."trashed_status" is null
or (trashed_status::text = 'draft')
or (trashed_status::text = 'pending')
or (trashed_status::text = 'publish')
or (trashed_status::text = 'trash'))
and (not (status::text = 'publish')
or "content_entries"."public_slug" is not null)
and ((published_at is not null
and (published_at >= '1000-01-01T00:00:00Z') is true
and published_at <= '9999-12-30T00:00:00Z'))
and ((created_at is not null
and (created_at >= '1000-01-01T00:00:00Z') is true
and created_at <= '9999-12-30T00:00:00Z'))
and ((updated_at is not null
and (updated_at >= '1000-01-01T00:00:00Z') is true
and updated_at <= '9999-12-30T00:00:00Z'))
and "content_entries"."published_at" <= $7
and ((select count(*) from content_few where term = 0) <= 100) order by "content_entries"."published_at" desc, "content_entries"."id" desc limit 10)
union all
(select "content_entries"."id" as "entry_id" from "content_entries" where "content_entries"."type" = $8
and "type"::text like $9
and "status" = $10
and "status"::text like $11
and (("status" = $12
and "status"::text like $13)
or ("status" = $14
and "status"::text like $15)
or ("status" = $16
and "status"::text like $17)
or ("status" = $18
and "status"::text like $19))
and ("content_entries"."trashed_status" is null
or ("trashed_status" = $20
and "trashed_status"::text like $21)
or ("trashed_status" = $22
and "trashed_status"::text like $23)
or ("trashed_status" = $24
and "trashed_status"::text like $25)
or ("trashed_status" = $26
and "trashed_status"::text like $27))
and (not ("status" = $28
and "status"::text like $29)
or "content_entries"."public_slug" is not null)
and "published_at" is not null
and "published_at" >= $30
and "published_at" <= $31
and "created_at" is not null
and "created_at" >= $32
and "created_at" <= $33
and "updated_at" is not null
and "updated_at" >= $34
and "updated_at" <= $35
and "content_entries"."published_at" <= $36
and "content_entries"."id" in (select "taggables"."taggable_id" from "taggables" where "taggables"."taggable_type" = $37
and "taggables"."tag_id" in (select "branch"."tag_id" from (with recursive branch (tag_id, step) as (select top.tag_id, 1 from content_terms top join tags on tags.id = top.tag_id where top.kind = $38
and top.slug = $39
and tags.type = $40
union all
select below.tag_id, branch.step + 1 from content_terms below join branch on below.parent_id = branch.tag_id join tags on tags.id = below.tag_id where branch.step < $41
and tags.type = $42) select tag_id from branch) branch))
and not ((select count(*) from content_few where term = 0) <= 100) order by "content_entries"."published_at" desc, "content_entries"."id" desc limit 10))) few cross join lateral (select * from content_entries where id = few.entry_id offset 0) content_entries

-- published, all of a category
select "content_entries"."id", "content_entries"."type", "content_entries"."title", "content_entries"."slug", "content_entries"."public_slug", "content_entries"."body", "content_entries"."excerpt", "content_entries"."status", "content_entries"."trashed_status", "content_entries"."author_id", "content_entries"."parent_id", "content_entries"."menu_order", "content_entries"."featured_media", "content_entries"."published_at", "content_entries"."month", "content_entries"."created_at", "content_entries"."updated_at" from "content_entries" where "content_entries"."type" = $1
and "type"::text like $2
and "status" = $3
and "status"::text like $4
and (("status" = $5
and "status"::text like $6)
or ("status" = $7
and "status"::text like $8)
or ("status" = $9
and "status"::text like $10)
or ("status" = $11
and "status"::text like $12))
and ("content_entries"."trashed_status" is null
or ("trashed_status" = $13
and "trashed_status"::text like $14)
or ("trashed_status" = $15
and "trashed_status"::text like $16)
or ("trashed_status" = $17
and "trashed_status"::text like $18)
or ("trashed_status" = $19
and "trashed_status"::text like $20))
and (not ("status" = $21
and "status"::text like $22)
or "content_entries"."public_slug" is not null)
and "published_at" is not null
and "published_at" >= $23
and "published_at" <= $24
and "created_at" is not null
and "created_at" >= $25
and "created_at" <= $26
and "updated_at" is not null
and "updated_at" >= $27
and "updated_at" <= $28
and "content_entries"."published_at" <= $29
and "content_entries"."id" in (select "taggables"."taggable_id" from "taggables" where "taggables"."taggable_type" = $30
and "taggables"."tag_id" in (select "branch"."tag_id" from (with recursive branch (tag_id, step) as (select top.tag_id, 1 from content_terms top join tags on tags.id = top.tag_id where top.kind = $31
and top.slug = $32
and tags.type = $33
union all
select below.tag_id, branch.step + 1 from content_terms below join branch on below.parent_id = branch.tag_id join tags on tags.id = below.tag_id where branch.step < $34
and tags.type = $35) select tag_id from branch) branch)) order by "content_entries"."published_at" desc, "content_entries"."id" desc

-- published, all of a category with few
select "id", "type", "title", "slug", "public_slug", "excerpt", "status", "trashed_status", "author_id", "parent_id", "menu_order", "featured_media", "published_at", "month", "created_at", "updated_at", "body" from (select "content_entries"."id" as "entry_id" from (select distinct "links"."taggable_id" as "entry_id" from (select "branch"."tag_id" from (with recursive branch (tag_id, step) as (select top.tag_id, 1 from content_terms top join tags on tags.id = top.tag_id where top.kind = $1
and top.slug = $2
and tags.type = $3
union all
select below.tag_id, branch.step + 1 from content_terms below join branch on below.parent_id = branch.tag_id join tags on tags.id = below.tag_id where branch.step < $4
and tags.type = $5) select tag_id from branch) branch) as "terms" cross join lateral (select "taggables"."taggable_id" from "taggables" where "taggables"."taggable_type" = $6
and "taggables"."tag_id" = "terms"."tag_id" offset 0) links) few cross join lateral (select * from content_entries where id = few.entry_id offset 0) content_entries where "content_entries"."type" = $7
and "type"::text like $8
and "status" = $9
and "status"::text like $10
and (("status" = $11
and "status"::text like $12)
or ("status" = $13
and "status"::text like $14)
or ("status" = $15
and "status"::text like $16)
or ("status" = $17
and "status"::text like $18))
and ("content_entries"."trashed_status" is null
or ("trashed_status" = $19
and "trashed_status"::text like $20)
or ("trashed_status" = $21
and "trashed_status"::text like $22)
or ("trashed_status" = $23
and "trashed_status"::text like $24)
or ("trashed_status" = $25
and "trashed_status"::text like $26))
and (not ("status" = $27
and "status"::text like $28)
or "content_entries"."public_slug" is not null)
and "published_at" is not null
and "published_at" >= $29
and "published_at" <= $30
and "created_at" is not null
and "created_at" >= $31
and "created_at" <= $32
and "updated_at" is not null
and "updated_at" >= $33
and "updated_at" <= $34
and "content_entries"."published_at" <= $35 order by "content_entries"."published_at" desc, "content_entries"."id" desc) few cross join lateral (select * from content_entries where id = few.entry_id offset 0) content_entries

-- published, counted in a category
select count(*) as "aggregate" from (with content_few (entry_id, term) as ((select "links"."taggable_id" as "entry_id", 0 as "term" from (select "branch"."tag_id" from (with recursive branch (tag_id, step) as (select top.tag_id, 1 from content_terms top join tags on tags.id = top.tag_id where top.kind = $1
and top.slug = $2
and tags.type = $3
union all
select below.tag_id, branch.step + 1 from content_terms below join branch on below.parent_id = branch.tag_id join tags on tags.id = below.tag_id where branch.step < $4
and tags.type = $5) select tag_id from branch) branch) as "terms" cross join lateral (select "taggables"."taggable_id" from "taggables" where "taggables"."taggable_type" = $6
and "taggables"."tag_id" = "terms"."tag_id" offset 0) links limit 101)) ((select "content_entries"."id" as "entry_id" from (select distinct "entry_id" from "content_few" where term = 0) few cross join lateral (select * from content_entries where id = few.entry_id offset 0) content_entries where "content_entries"."type" = $7
and "type"::text like $8
and "status" = $9
and "status"::text like $10
and (("status" = $11
and "status"::text like $12)
or ("status" = $13
and "status"::text like $14)
or ("status" = $15
and "status"::text like $16)
or ("status" = $17
and "status"::text like $18))
and ("content_entries"."trashed_status" is null
or ("trashed_status" = $19
and "trashed_status"::text like $20)
or ("trashed_status" = $21
and "trashed_status"::text like $22)
or ("trashed_status" = $23
and "trashed_status"::text like $24)
or ("trashed_status" = $25
and "trashed_status"::text like $26))
and (not ("status" = $27
and "status"::text like $28)
or "content_entries"."public_slug" is not null)
and "published_at" is not null
and "published_at" >= $29
and "published_at" <= $30
and "created_at" is not null
and "created_at" >= $31
and "created_at" <= $32
and "updated_at" is not null
and "updated_at" >= $33
and "updated_at" <= $34
and "content_entries"."published_at" <= $35
and ((select count(*) from content_few where term = 0) <= 100))
union all
(select "content_entries"."id" as "entry_id" from "content_entries" where "content_entries"."type" = $36
and "type"::text like $37
and "status" = $38
and "status"::text like $39
and (("status" = $40
and "status"::text like $41)
or ("status" = $42
and "status"::text like $43)
or ("status" = $44
and "status"::text like $45)
or ("status" = $46
and "status"::text like $47))
and ("content_entries"."trashed_status" is null
or ("trashed_status" = $48
and "trashed_status"::text like $49)
or ("trashed_status" = $50
and "trashed_status"::text like $51)
or ("trashed_status" = $52
and "trashed_status"::text like $53)
or ("trashed_status" = $54
and "trashed_status"::text like $55))
and (not ("status" = $56
and "status"::text like $57)
or "content_entries"."public_slug" is not null)
and "published_at" is not null
and "published_at" >= $58
and "published_at" <= $59
and "created_at" is not null
and "created_at" >= $60
and "created_at" <= $61
and "updated_at" is not null
and "updated_at" >= $62
and "updated_at" <= $63
and "content_entries"."published_at" <= $64
and "content_entries"."id" in (select "taggables"."taggable_id" from "taggables" where "taggables"."taggable_type" = $65
and "taggables"."tag_id" in (select "branch"."tag_id" from (with recursive branch (tag_id, step) as (select top.tag_id, 1 from content_terms top join tags on tags.id = top.tag_id where top.kind = $66
and top.slug = $67
and tags.type = $68
union all
select below.tag_id, branch.step + 1 from content_terms below join branch on below.parent_id = branch.tag_id join tags on tags.id = below.tag_id where branch.step < $69
and tags.type = $70) select tag_id from branch) branch))
and not ((select count(*) from content_few where term = 0) <= 100)))) few

-- published, narrowed by the site
select "content_entries"."id", "content_entries"."type", "content_entries"."title", "content_entries"."slug", "content_entries"."public_slug", "content_entries"."body", "content_entries"."excerpt", "content_entries"."status", "content_entries"."trashed_status", "content_entries"."author_id", "content_entries"."parent_id", "content_entries"."menu_order", "content_entries"."featured_media", "content_entries"."published_at", "content_entries"."month", "content_entries"."created_at", "content_entries"."updated_at" from "content_entries" where "content_entries"."type" = $1
and "type"::text like $2
and "status" = $3
and "status"::text like $4
and (("status" = $5
and "status"::text like $6)
or ("status" = $7
and "status"::text like $8)
or ("status" = $9
and "status"::text like $10)
or ("status" = $11
and "status"::text like $12))
and ("content_entries"."trashed_status" is null
or ("trashed_status" = $13
and "trashed_status"::text like $14)
or ("trashed_status" = $15
and "trashed_status"::text like $16)
or ("trashed_status" = $17
and "trashed_status"::text like $18)
or ("trashed_status" = $19
and "trashed_status"::text like $20))
and (not ("status" = $21
and "status"::text like $22)
or "content_entries"."public_slug" is not null)
and "published_at" is not null
and "published_at" >= $23
and "published_at" <= $24
and "created_at" is not null
and "created_at" >= $25
and "created_at" <= $26
and "updated_at" is not null
and "updated_at" >= $27
and "updated_at" <= $28
and "content_entries"."published_at" <= $29
and "content_entries"."author_id" = $30 order by "content_entries"."published_at" desc, "content_entries"."id" desc limit 10

-- published, counted
select count(*) as "aggregate" from "content_entries" where "content_entries"."type" = $1
and "type"::text like $2
and "status" = $3
and "status"::text like $4
and (("status" = $5
and "status"::text like $6)
or ("status" = $7
and "status"::text like $8)
or ("status" = $9
and "status"::text like $10)
or ("status" = $11
and "status"::text like $12))
and ("content_entries"."trashed_status" is null
or ("trashed_status" = $13
and "trashed_status"::text like $14)
or ("trashed_status" = $15
and "trashed_status"::text like $16)
or ("trashed_status" = $17
and "trashed_status"::text like $18)
or ("trashed_status" = $19
and "trashed_status"::text like $20))
and (not ("status" = $21
and "status"::text like $22)
or "content_entries"."public_slug" is not null)
and "published_at" is not null
and "published_at" >= $23
and "published_at" <= $24
and "created_at" is not null
and "created_at" >= $25
and "created_at" <= $26
and "updated_at" is not null
and "updated_at" >= $27
and "updated_at" <= $28
and "content_entries"."published_at" <= $29

-- the tags most posts have
select "tags"."id", "tags"."name", "content_terms"."slug", "content_terms"."description", "content_terms"."parent_id" from "content_terms" inner join "tags" on "tags"."id" = "content_terms"."tag_id" inner join (select "counted"."tag_id", "counted"."posts" from (select "taggables"."tag_id" as "tag_id", count(*) as "posts" from "taggables" inner join "content_entries" on "content_entries"."id" = "taggables"."taggable_id" where "taggables"."taggable_type" = $1
and "content_entries"."type" = $2
and "type"::text like $3
and "status" = $4
and "status"::text like $5
and (("status" = $6
and "status"::text like $7)
or ("status" = $8
and "status"::text like $9)
or ("status" = $10
and "status"::text like $11)
or ("status" = $12
and "status"::text like $13))
and ("content_entries"."trashed_status" is null
or ("trashed_status" = $14
and "trashed_status"::text like $15)
or ("trashed_status" = $16
and "trashed_status"::text like $17)
or ("trashed_status" = $18
and "trashed_status"::text like $19)
or ("trashed_status" = $20
and "trashed_status"::text like $21))
and (not ("status" = $22
and "status"::text like $23)
or "content_entries"."public_slug" is not null)
and "published_at" is not null
and "published_at" >= $24
and "published_at" <= $25
and "created_at" is not null
and "created_at" >= $26
and "created_at" <= $27
and "updated_at" is not null
and "updated_at" >= $28
and "updated_at" <= $29
and "content_entries"."published_at" <= $30 group by "taggables"."tag_id") as "counted" inner join "tags" on "tags"."id" = "counted"."tag_id" where "tags"."type" = $31 order by "counted"."posts" desc, "counted"."tag_id" asc limit 45) as "used" on "used"."tag_id" = "content_terms"."tag_id" where "content_terms"."kind" = $32
and "tags"."type" = $33

-- next_to
(select "id", "title", "public_slug", "excerpt", "author_id", "parent_id", "menu_order", "featured_media", "published_at", "updated_at", "type" as "kind", $1 as "side" from "content_entries" where (type::text = 'post')
and (status::text = 'publish')
and ((status::text = 'draft')
or (status::text = 'pending')
or (status::text = 'publish')
or (status::text = 'trash'))
and ("content_entries"."trashed_status" is null
or (trashed_status::text = 'draft')
or (trashed_status::text = 'pending')
or (trashed_status::text = 'publish')
or (trashed_status::text = 'trash'))
and (not (status::text = 'publish')
or "content_entries"."public_slug" is not null)
and ((published_at is not null
and (published_at >= '1000-01-01T00:00:00Z') is true
and published_at <= '9999-12-30T00:00:00Z'))
and ((created_at is not null
and (created_at >= '1000-01-01T00:00:00Z') is true
and created_at <= '9999-12-30T00:00:00Z'))
and ((updated_at is not null
and (updated_at >= '1000-01-01T00:00:00Z') is true
and updated_at <= '9999-12-30T00:00:00Z'))
and "content_entries"."id" <> $2
and "content_entries"."published_at" = $3
and "content_entries"."published_at" <= $4
and "content_entries"."id" < $5 order by "content_entries"."id" desc limit 1)
union all
(select "id", "title", "public_slug", "excerpt", "author_id", "parent_id", "menu_order", "featured_media", "published_at", "updated_at", "type" as "kind", $6 as "side" from "content_entries" where (type::text = 'post')
and (status::text = 'publish')
and ((status::text = 'draft')
or (status::text = 'pending')
or (status::text = 'publish')
or (status::text = 'trash'))
and ("content_entries"."trashed_status" is null
or (trashed_status::text = 'draft')
or (trashed_status::text = 'pending')
or (trashed_status::text = 'publish')
or (trashed_status::text = 'trash'))
and (not (status::text = 'publish')
or "content_entries"."public_slug" is not null)
and ((published_at is not null
and (published_at >= '1000-01-01T00:00:00Z') is true
and published_at <= '9999-12-30T00:00:00Z'))
and ((created_at is not null
and (created_at >= '1000-01-01T00:00:00Z') is true
and created_at <= '9999-12-30T00:00:00Z'))
and ((updated_at is not null
and (updated_at >= '1000-01-01T00:00:00Z') is true
and updated_at <= '9999-12-30T00:00:00Z'))
and "content_entries"."id" <> $7
and "content_entries"."published_at" = (select "content_entries"."published_at" from "content_entries" where (type::text = 'post')
and (status::text = 'publish')
and ((status::text = 'draft')
or (status::text = 'pending')
or (status::text = 'publish')
or (status::text = 'trash'))
and ("content_entries"."trashed_status" is null
or (trashed_status::text = 'draft')
or (trashed_status::text = 'pending')
or (trashed_status::text = 'publish')
or (trashed_status::text = 'trash'))
and (not (status::text = 'publish')
or "content_entries"."public_slug" is not null)
and ((published_at is not null
and (published_at >= '1000-01-01T00:00:00Z') is true
and published_at <= '9999-12-30T00:00:00Z'))
and ((created_at is not null
and (created_at >= '1000-01-01T00:00:00Z') is true
and created_at <= '9999-12-30T00:00:00Z'))
and ((updated_at is not null
and (updated_at >= '1000-01-01T00:00:00Z') is true
and updated_at <= '9999-12-30T00:00:00Z'))
and "content_entries"."id" <> $8
and "content_entries"."published_at" < $9 order by "content_entries"."published_at" desc limit 1) order by "content_entries"."id" desc limit 1)
union all
(select "id", "title", "public_slug", "excerpt", "author_id", "parent_id", "menu_order", "featured_media", "published_at", "updated_at", "type" as "kind", $10 as "side" from "content_entries" where (type::text = 'post')
and (status::text = 'publish')
and ((status::text = 'draft')
or (status::text = 'pending')
or (status::text = 'publish')
or (status::text = 'trash'))
and ("content_entries"."trashed_status" is null
or (trashed_status::text = 'draft')
or (trashed_status::text = 'pending')
or (trashed_status::text = 'publish')
or (trashed_status::text = 'trash'))
and (not (status::text = 'publish')
or "content_entries"."public_slug" is not null)
and ((published_at is not null
and (published_at >= '1000-01-01T00:00:00Z') is true
and published_at <= '9999-12-30T00:00:00Z'))
and ((created_at is not null
and (created_at >= '1000-01-01T00:00:00Z') is true
and created_at <= '9999-12-30T00:00:00Z'))
and ((updated_at is not null
and (updated_at >= '1000-01-01T00:00:00Z') is true
and updated_at <= '9999-12-30T00:00:00Z'))
and "content_entries"."id" <> $11
and "content_entries"."published_at" = $12
and "content_entries"."published_at" <= $13
and "content_entries"."id" > $14 order by "content_entries"."id" asc limit 1)
union all
(select "id", "title", "public_slug", "excerpt", "author_id", "parent_id", "menu_order", "featured_media", "published_at", "updated_at", "type" as "kind", $15 as "side" from "content_entries" where (type::text = 'post')
and (status::text = 'publish')
and ((status::text = 'draft')
or (status::text = 'pending')
or (status::text = 'publish')
or (status::text = 'trash'))
and ("content_entries"."trashed_status" is null
or (trashed_status::text = 'draft')
or (trashed_status::text = 'pending')
or (trashed_status::text = 'publish')
or (trashed_status::text = 'trash'))
and (not (status::text = 'publish')
or "content_entries"."public_slug" is not null)
and ((published_at is not null
and (published_at >= '1000-01-01T00:00:00Z') is true
and published_at <= '9999-12-30T00:00:00Z'))
and ((created_at is not null
and (created_at >= '1000-01-01T00:00:00Z') is true
and created_at <= '9999-12-30T00:00:00Z'))
and ((updated_at is not null
and (updated_at >= '1000-01-01T00:00:00Z') is true
and updated_at <= '9999-12-30T00:00:00Z'))
and "content_entries"."id" <> $16
and "content_entries"."published_at" = (select "content_entries"."published_at" from "content_entries" where (type::text = 'post')
and (status::text = 'publish')
and ((status::text = 'draft')
or (status::text = 'pending')
or (status::text = 'publish')
or (status::text = 'trash'))
and ("content_entries"."trashed_status" is null
or (trashed_status::text = 'draft')
or (trashed_status::text = 'pending')
or (trashed_status::text = 'publish')
or (trashed_status::text = 'trash'))
and (not (status::text = 'publish')
or "content_entries"."public_slug" is not null)
and ((published_at is not null
and (published_at >= '1000-01-01T00:00:00Z') is true
and published_at <= '9999-12-30T00:00:00Z'))
and ((created_at is not null
and (created_at >= '1000-01-01T00:00:00Z') is true
and created_at <= '9999-12-30T00:00:00Z'))
and ((updated_at is not null
and (updated_at >= '1000-01-01T00:00:00Z') is true
and updated_at <= '9999-12-30T00:00:00Z'))
and "content_entries"."id" <> $17
and "content_entries"."published_at" > $18
and "content_entries"."published_at" <= $19 order by "content_entries"."published_at" asc limit 1) order by "content_entries"."id" asc limit 1)

-- the list of posts, for an administrator
select "id", "title", "status", "trashed_status", "author_id", "published_at", "updated_at", "public_slug", "parent_id", "menu_order", (((status::text = 'draft')
or (status::text = 'pending')
or (status::text = 'publish')
or (status::text = 'trash'))
and ("content_entries"."trashed_status" is null
or (trashed_status::text = 'draft')
or (trashed_status::text = 'pending')
or (trashed_status::text = 'publish')
or (trashed_status::text = 'trash'))
and (not (status::text = 'publish')
or "content_entries"."public_slug" is not null)
and ((published_at is not null
and (published_at >= '1000-01-01T00:00:00Z') is true
and published_at <= '9999-12-30T00:00:00Z'))
and ((created_at is not null
and (created_at >= '1000-01-01T00:00:00Z') is true
and created_at <= '9999-12-30T00:00:00Z'))
and ((updated_at is not null
and (updated_at >= '1000-01-01T00:00:00Z') is true
and updated_at <= '9999-12-30T00:00:00Z'))) as "known" from "content_entries" where (type::text = 'post')
and not ((status::text = 'trash')
and ((status::text = 'draft')
or (status::text = 'pending')
or (status::text = 'publish')
or (status::text = 'trash'))
and ("content_entries"."trashed_status" is null
or (trashed_status::text = 'draft')
or (trashed_status::text = 'pending')
or (trashed_status::text = 'publish')
or (trashed_status::text = 'trash'))
and (not (status::text = 'publish')
or "content_entries"."public_slug" is not null)
and ((published_at is not null
and (published_at >= '1000-01-01T00:00:00Z') is true
and published_at <= '9999-12-30T00:00:00Z'))
and ((created_at is not null
and (created_at >= '1000-01-01T00:00:00Z') is true
and created_at <= '9999-12-30T00:00:00Z'))
and ((updated_at is not null
and (updated_at >= '1000-01-01T00:00:00Z') is true
and updated_at <= '9999-12-30T00:00:00Z'))) order by "content_entries"."published_at" desc, "content_entries"."id" desc limit 20 offset 0

-- the drafts, for an administrator
select "id", "title", "status", "trashed_status", "author_id", "published_at", "updated_at", "public_slug", "parent_id", "menu_order", (((status::text = 'draft')
or (status::text = 'pending')
or (status::text = 'publish')
or (status::text = 'trash'))
and ("content_entries"."trashed_status" is null
or (trashed_status::text = 'draft')
or (trashed_status::text = 'pending')
or (trashed_status::text = 'publish')
or (trashed_status::text = 'trash'))
and (not (status::text = 'publish')
or "content_entries"."public_slug" is not null)
and ((published_at is not null
and (published_at >= '1000-01-01T00:00:00Z') is true
and published_at <= '9999-12-30T00:00:00Z'))
and ((created_at is not null
and (created_at >= '1000-01-01T00:00:00Z') is true
and created_at <= '9999-12-30T00:00:00Z'))
and ((updated_at is not null
and (updated_at >= '1000-01-01T00:00:00Z') is true
and updated_at <= '9999-12-30T00:00:00Z'))) as "known" from "content_entries" where (type::text = 'post')
and (((status::text = 'draft')
and ((status::text = 'draft')
or (status::text = 'pending')
or (status::text = 'publish')
or (status::text = 'trash'))
and ("content_entries"."trashed_status" is null
or (trashed_status::text = 'draft')
or (trashed_status::text = 'pending')
or (trashed_status::text = 'publish')
or (trashed_status::text = 'trash'))
and (not (status::text = 'publish')
or "content_entries"."public_slug" is not null)
and ((published_at is not null
and (published_at >= '1000-01-01T00:00:00Z') is true
and published_at <= '9999-12-30T00:00:00Z'))
and ((created_at is not null
and (created_at >= '1000-01-01T00:00:00Z') is true
and created_at <= '9999-12-30T00:00:00Z'))
and ((updated_at is not null
and (updated_at >= '1000-01-01T00:00:00Z') is true
and updated_at <= '9999-12-30T00:00:00Z')))
or not (((status::text = 'draft')
or (status::text = 'pending')
or (status::text = 'publish')
or (status::text = 'trash'))
and ("content_entries"."trashed_status" is null
or (trashed_status::text = 'draft')
or (trashed_status::text = 'pending')
or (trashed_status::text = 'publish')
or (trashed_status::text = 'trash'))
and (not (status::text = 'publish')
or "content_entries"."public_slug" is not null)
and ((published_at is not null
and (published_at >= '1000-01-01T00:00:00Z') is true
and published_at <= '9999-12-30T00:00:00Z'))
and ((created_at is not null
and (created_at >= '1000-01-01T00:00:00Z') is true
and created_at <= '9999-12-30T00:00:00Z'))
and ((updated_at is not null
and (updated_at >= '1000-01-01T00:00:00Z') is true
and updated_at <= '9999-12-30T00:00:00Z')))) order by "content_entries"."published_at" desc, "content_entries"."id" desc limit 20 offset 0

-- the list of posts, for a contributor
select "id", "title", "status", "trashed_status", "author_id", "published_at", "updated_at", "public_slug", "parent_id", "menu_order", (((status::text = 'draft')
or (status::text = 'pending')
or (status::text = 'publish')
or (status::text = 'trash'))
and ("content_entries"."trashed_status" is null
or (trashed_status::text = 'draft')
or (trashed_status::text = 'pending')
or (trashed_status::text = 'publish')
or (trashed_status::text = 'trash'))
and (not (status::text = 'publish')
or "content_entries"."public_slug" is not null)
and ((published_at is not null
and (published_at >= '1000-01-01T00:00:00Z') is true
and published_at <= '9999-12-30T00:00:00Z'))
and ((created_at is not null
and (created_at >= '1000-01-01T00:00:00Z') is true
and created_at <= '9999-12-30T00:00:00Z'))
and ((updated_at is not null
and (updated_at >= '1000-01-01T00:00:00Z') is true
and updated_at <= '9999-12-30T00:00:00Z'))) as "known" from "content_entries" where (type::text = 'post')
and not ((status::text = 'trash')
and ((status::text = 'draft')
or (status::text = 'pending')
or (status::text = 'publish')
or (status::text = 'trash'))
and ("content_entries"."trashed_status" is null
or (trashed_status::text = 'draft')
or (trashed_status::text = 'pending')
or (trashed_status::text = 'publish')
or (trashed_status::text = 'trash'))
and (not (status::text = 'publish')
or "content_entries"."public_slug" is not null)
and ((published_at is not null
and (published_at >= '1000-01-01T00:00:00Z') is true
and published_at <= '9999-12-30T00:00:00Z'))
and ((created_at is not null
and (created_at >= '1000-01-01T00:00:00Z') is true
and created_at <= '9999-12-30T00:00:00Z'))
and ((updated_at is not null
and (updated_at >= '1000-01-01T00:00:00Z') is true
and updated_at <= '9999-12-30T00:00:00Z')))
and ("content_entries"."author_id" = $1
or ((status::text = 'publish')
and "content_entries"."published_at" <= $2))
and ((status::text = 'draft')
or (status::text = 'pending')
or (status::text = 'publish')
or (status::text = 'trash'))
and ("content_entries"."trashed_status" is null
or (trashed_status::text = 'draft')
or (trashed_status::text = 'pending')
or (trashed_status::text = 'publish')
or (trashed_status::text = 'trash'))
and (not (status::text = 'publish')
or "content_entries"."public_slug" is not null)
and ((published_at is not null
and (published_at >= '1000-01-01T00:00:00Z') is true
and published_at <= '9999-12-30T00:00:00Z'))
and ((created_at is not null
and (created_at >= '1000-01-01T00:00:00Z') is true
and created_at <= '9999-12-30T00:00:00Z'))
and ((updated_at is not null
and (updated_at >= '1000-01-01T00:00:00Z') is true
and updated_at <= '9999-12-30T00:00:00Z')) order by "content_entries"."published_at" desc, "content_entries"."id" desc limit 20 offset 0

-- the Trash, for a contributor
select "id", "title", "status", "trashed_status", "author_id", "published_at", "updated_at", "public_slug", "parent_id", "menu_order", (((status::text = 'draft')
or (status::text = 'pending')
or (status::text = 'publish')
or (status::text = 'trash'))
and ("content_entries"."trashed_status" is null
or (trashed_status::text = 'draft')
or (trashed_status::text = 'pending')
or (trashed_status::text = 'publish')
or (trashed_status::text = 'trash'))
and (not (status::text = 'publish')
or "content_entries"."public_slug" is not null)
and ((published_at is not null
and (published_at >= '1000-01-01T00:00:00Z') is true
and published_at <= '9999-12-30T00:00:00Z'))
and ((created_at is not null
and (created_at >= '1000-01-01T00:00:00Z') is true
and created_at <= '9999-12-30T00:00:00Z'))
and ((updated_at is not null
and (updated_at >= '1000-01-01T00:00:00Z') is true
and updated_at <= '9999-12-30T00:00:00Z'))) as "known" from "content_entries" where (type::text = 'post')
and (status::text = 'trash')
and ((status::text = 'draft')
or (status::text = 'pending')
or (status::text = 'publish')
or (status::text = 'trash'))
and ("content_entries"."trashed_status" is null
or (trashed_status::text = 'draft')
or (trashed_status::text = 'pending')
or (trashed_status::text = 'publish')
or (trashed_status::text = 'trash'))
and (not (status::text = 'publish')
or "content_entries"."public_slug" is not null)
and ((published_at is not null
and (published_at >= '1000-01-01T00:00:00Z') is true
and published_at <= '9999-12-30T00:00:00Z'))
and ((created_at is not null
and (created_at >= '1000-01-01T00:00:00Z') is true
and created_at <= '9999-12-30T00:00:00Z'))
and ((updated_at is not null
and (updated_at >= '1000-01-01T00:00:00Z') is true
and updated_at <= '9999-12-30T00:00:00Z'))
and ("content_entries"."author_id" = $1
or ((status::text = 'publish')
and "content_entries"."published_at" <= $2))
and ((status::text = 'draft')
or (status::text = 'pending')
or (status::text = 'publish')
or (status::text = 'trash'))
and ("content_entries"."trashed_status" is null
or (trashed_status::text = 'draft')
or (trashed_status::text = 'pending')
or (trashed_status::text = 'publish')
or (trashed_status::text = 'trash'))
and (not (status::text = 'publish')
or "content_entries"."public_slug" is not null)
and ((published_at is not null
and (published_at >= '1000-01-01T00:00:00Z') is true
and published_at <= '9999-12-30T00:00:00Z'))
and ((created_at is not null
and (created_at >= '1000-01-01T00:00:00Z') is true
and created_at <= '9999-12-30T00:00:00Z'))
and ((updated_at is not null
and (updated_at >= '1000-01-01T00:00:00Z') is true
and updated_at <= '9999-12-30T00:00:00Z')) order by "content_entries"."published_at" desc, "content_entries"."id" desc limit 20 offset 0
