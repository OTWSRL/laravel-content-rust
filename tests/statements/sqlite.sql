-- find_published
select `content_entries`.`id`, `content_entries`.`type`, `content_entries`.`title`, `content_entries`.`slug`, `content_entries`.`public_slug`, `content_entries`.`body`, `content_entries`.`excerpt`, `content_entries`.`status`, `content_entries`.`trashed_status`, `content_entries`.`author_id`, `content_entries`.`parent_id`, `content_entries`.`menu_order`, `content_entries`.`featured_media`, `content_entries`.`published_at`, `content_entries`.`month`, `content_entries`.`created_at`, `content_entries`.`updated_at` from `content_entries` where ((type = 'post'
and type glob +'post'))
and ((status = 'publish'
and status glob +'publish'))
and ((typeof(type) = 'text'
and typeof(title) = 'text'
and typeof(slug) = 'text'
and typeof(body) = 'text'
and typeof(excerpt) = 'text'
and typeof(status) = 'text'
and typeof(author_id) = 'integer'
and typeof(menu_order) = 'integer'
and typeof(month) = 'integer'
and menu_order between -2147483648
and 2147483647
and month between -2147483648
and 2147483647
and typeof(public_slug) in ('text', 'null')
and typeof(trashed_status) in ('text', 'null')
and typeof(parent_id) in ('integer', 'null')
and typeof(featured_media) in ('integer', 'null')))
and (((+status = 'draft'
and +status glob +'draft'))
or ((+status = 'pending'
and +status glob +'pending'))
or ((+status = 'publish'
and +status glob +'publish'))
or ((+status = 'trash'
and +status glob +'trash')))
and (`content_entries`.`trashed_status` is null
or ((trashed_status = 'draft'
and trashed_status glob +'draft'))
or ((trashed_status = 'pending'
and trashed_status glob +'pending'))
or ((trashed_status = 'publish'
and trashed_status glob +'publish'))
or ((trashed_status = 'trash'
and trashed_status glob +'trash')))
and (not ((status = 'publish'
and status glob +'publish'))
or `content_entries`.`public_slug` is not null)
and ((typeof(published_at) = 'text'
and (published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', published_at) is substr(published_at, 1, 19)))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((typeof(created_at) = 'text'
and (created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', created_at) is substr(created_at, 1, 19)))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((typeof(updated_at) = 'text'
and (updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', updated_at) is substr(updated_at, 1, 19)))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?
and `content_entries`.`published_at` <= ?
and `content_entries`.`public_slug` = ?

-- published
select `content_entries`.`id`, `content_entries`.`type`, `content_entries`.`title`, `content_entries`.`slug`, `content_entries`.`public_slug`, `content_entries`.`body`, `content_entries`.`excerpt`, `content_entries`.`status`, `content_entries`.`trashed_status`, `content_entries`.`author_id`, `content_entries`.`parent_id`, `content_entries`.`menu_order`, `content_entries`.`featured_media`, `content_entries`.`published_at`, `content_entries`.`month`, `content_entries`.`created_at`, `content_entries`.`updated_at` from `content_entries` where ((type = 'page'
and type glob +'page'))
and ((status = 'publish'
and status glob +'publish'))
and ((typeof(type) = 'text'
and typeof(title) = 'text'
and typeof(slug) = 'text'
and typeof(body) = 'text'
and typeof(excerpt) = 'text'
and typeof(status) = 'text'
and typeof(author_id) = 'integer'
and typeof(menu_order) = 'integer'
and typeof(month) = 'integer'
and menu_order between -2147483648
and 2147483647
and month between -2147483648
and 2147483647
and typeof(public_slug) in ('text', 'null')
and typeof(trashed_status) in ('text', 'null')
and typeof(parent_id) in ('integer', 'null')
and typeof(featured_media) in ('integer', 'null')))
and (((+status = 'draft'
and +status glob +'draft'))
or ((+status = 'pending'
and +status glob +'pending'))
or ((+status = 'publish'
and +status glob +'publish'))
or ((+status = 'trash'
and +status glob +'trash')))
and (`content_entries`.`trashed_status` is null
or ((trashed_status = 'draft'
and trashed_status glob +'draft'))
or ((trashed_status = 'pending'
and trashed_status glob +'pending'))
or ((trashed_status = 'publish'
and trashed_status glob +'publish'))
or ((trashed_status = 'trash'
and trashed_status glob +'trash')))
and (not ((status = 'publish'
and status glob +'publish'))
or `content_entries`.`public_slug` is not null)
and ((typeof(published_at) = 'text'
and (published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', published_at) is substr(published_at, 1, 19)))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((typeof(created_at) = 'text'
and (created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', created_at) is substr(created_at, 1, 19)))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((typeof(updated_at) = 'text'
and (updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', updated_at) is substr(updated_at, 1, 19)))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?
and `content_entries`.`published_at` <= ? order by `content_entries`.`published_at` desc, `content_entries`.`id` desc limit 10

-- published, further on
select `content_entries`.`id`, `content_entries`.`type`, `content_entries`.`title`, `content_entries`.`slug`, `content_entries`.`public_slug`, `content_entries`.`body`, `content_entries`.`excerpt`, `content_entries`.`status`, `content_entries`.`trashed_status`, `content_entries`.`author_id`, `content_entries`.`parent_id`, `content_entries`.`menu_order`, `content_entries`.`featured_media`, `content_entries`.`published_at`, `content_entries`.`month`, `content_entries`.`created_at`, `content_entries`.`updated_at` from `content_entries` where ((type = 'page'
and type glob +'page'))
and ((status = 'publish'
and status glob +'publish'))
and ((typeof(type) = 'text'
and typeof(title) = 'text'
and typeof(slug) = 'text'
and typeof(body) = 'text'
and typeof(excerpt) = 'text'
and typeof(status) = 'text'
and typeof(author_id) = 'integer'
and typeof(menu_order) = 'integer'
and typeof(month) = 'integer'
and menu_order between -2147483648
and 2147483647
and month between -2147483648
and 2147483647
and typeof(public_slug) in ('text', 'null')
and typeof(trashed_status) in ('text', 'null')
and typeof(parent_id) in ('integer', 'null')
and typeof(featured_media) in ('integer', 'null')))
and (((+status = 'draft'
and +status glob +'draft'))
or ((+status = 'pending'
and +status glob +'pending'))
or ((+status = 'publish'
and +status glob +'publish'))
or ((+status = 'trash'
and +status glob +'trash')))
and (`content_entries`.`trashed_status` is null
or ((trashed_status = 'draft'
and trashed_status glob +'draft'))
or ((trashed_status = 'pending'
and trashed_status glob +'pending'))
or ((trashed_status = 'publish'
and trashed_status glob +'publish'))
or ((trashed_status = 'trash'
and trashed_status glob +'trash')))
and (not ((status = 'publish'
and status glob +'publish'))
or `content_entries`.`public_slug` is not null)
and ((typeof(published_at) = 'text'
and (published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', published_at) is substr(published_at, 1, 19)))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((typeof(created_at) = 'text'
and (created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', created_at) is substr(created_at, 1, 19)))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((typeof(updated_at) = 'text'
and (updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', updated_at) is substr(updated_at, 1, 19)))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?
and `content_entries`.`published_at` <= ? order by `content_entries`.`published_at` desc, `content_entries`.`id` desc limit 10 offset 20

-- published, in a category
select `content_entries`.`id`, `content_entries`.`type`, `content_entries`.`title`, `content_entries`.`slug`, `content_entries`.`public_slug`, `content_entries`.`body`, `content_entries`.`excerpt`, `content_entries`.`status`, `content_entries`.`trashed_status`, `content_entries`.`author_id`, `content_entries`.`parent_id`, `content_entries`.`menu_order`, `content_entries`.`featured_media`, `content_entries`.`published_at`, `content_entries`.`month`, `content_entries`.`created_at`, `content_entries`.`updated_at` from `content_entries` where ((type = 'post'
and type glob +'post'))
and ((status = 'publish'
and status glob +'publish'))
and ((typeof(type) = 'text'
and typeof(title) = 'text'
and typeof(slug) = 'text'
and typeof(body) = 'text'
and typeof(excerpt) = 'text'
and typeof(status) = 'text'
and typeof(author_id) = 'integer'
and typeof(menu_order) = 'integer'
and typeof(month) = 'integer'
and menu_order between -2147483648
and 2147483647
and month between -2147483648
and 2147483647
and typeof(public_slug) in ('text', 'null')
and typeof(trashed_status) in ('text', 'null')
and typeof(parent_id) in ('integer', 'null')
and typeof(featured_media) in ('integer', 'null')))
and (((+status = 'draft'
and +status glob +'draft'))
or ((+status = 'pending'
and +status glob +'pending'))
or ((+status = 'publish'
and +status glob +'publish'))
or ((+status = 'trash'
and +status glob +'trash')))
and (`content_entries`.`trashed_status` is null
or ((trashed_status = 'draft'
and trashed_status glob +'draft'))
or ((trashed_status = 'pending'
and trashed_status glob +'pending'))
or ((trashed_status = 'publish'
and trashed_status glob +'publish'))
or ((trashed_status = 'trash'
and trashed_status glob +'trash')))
and (not ((status = 'publish'
and status glob +'publish'))
or `content_entries`.`public_slug` is not null)
and ((typeof(published_at) = 'text'
and (published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', published_at) is substr(published_at, 1, 19)))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((typeof(created_at) = 'text'
and (created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', created_at) is substr(created_at, 1, 19)))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((typeof(updated_at) = 'text'
and (updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', updated_at) is substr(updated_at, 1, 19)))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?
and `content_entries`.`published_at` <= ?
and +"content_entries"."id" in (select `taggables`.`taggable_id` from `taggables` where +"taggables"."taggable_type" = ?
and `taggables`.`tag_id` in (select `branch`.`tag_id` from (with recursive branch (tag_id, step) as (select top.tag_id, 1 from content_terms top join tags on tags.id = top.tag_id where top.kind = ?
and top.slug = ?
and tags.type = ?
union all
select below.tag_id, branch.step + 1 from content_terms below join branch on below.parent_id = branch.tag_id join tags on tags.id = below.tag_id where branch.step < ?
and tags.type = ?) select tag_id from branch) branch)) order by `content_entries`.`published_at` desc, `content_entries`.`id` desc limit 10

-- published, all of a category
select `content_entries`.`id`, `content_entries`.`type`, `content_entries`.`title`, `content_entries`.`slug`, `content_entries`.`public_slug`, `content_entries`.`body`, `content_entries`.`excerpt`, `content_entries`.`status`, `content_entries`.`trashed_status`, `content_entries`.`author_id`, `content_entries`.`parent_id`, `content_entries`.`menu_order`, `content_entries`.`featured_media`, `content_entries`.`published_at`, `content_entries`.`month`, `content_entries`.`created_at`, `content_entries`.`updated_at` from `content_entries` where ((type = 'post'
and type glob +'post'))
and ((status = 'publish'
and status glob +'publish'))
and ((typeof(type) = 'text'
and typeof(title) = 'text'
and typeof(slug) = 'text'
and typeof(body) = 'text'
and typeof(excerpt) = 'text'
and typeof(status) = 'text'
and typeof(author_id) = 'integer'
and typeof(menu_order) = 'integer'
and typeof(month) = 'integer'
and menu_order between -2147483648
and 2147483647
and month between -2147483648
and 2147483647
and typeof(public_slug) in ('text', 'null')
and typeof(trashed_status) in ('text', 'null')
and typeof(parent_id) in ('integer', 'null')
and typeof(featured_media) in ('integer', 'null')))
and (((+status = 'draft'
and +status glob +'draft'))
or ((+status = 'pending'
and +status glob +'pending'))
or ((+status = 'publish'
and +status glob +'publish'))
or ((+status = 'trash'
and +status glob +'trash')))
and (`content_entries`.`trashed_status` is null
or ((trashed_status = 'draft'
and trashed_status glob +'draft'))
or ((trashed_status = 'pending'
and trashed_status glob +'pending'))
or ((trashed_status = 'publish'
and trashed_status glob +'publish'))
or ((trashed_status = 'trash'
and trashed_status glob +'trash')))
and (not ((status = 'publish'
and status glob +'publish'))
or `content_entries`.`public_slug` is not null)
and ((typeof(published_at) = 'text'
and (published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', published_at) is substr(published_at, 1, 19)))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((typeof(created_at) = 'text'
and (created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', created_at) is substr(created_at, 1, 19)))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((typeof(updated_at) = 'text'
and (updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', updated_at) is substr(updated_at, 1, 19)))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?
and `content_entries`.`published_at` <= ?
and +"content_entries"."id" in (select `taggables`.`taggable_id` from `taggables` where +"taggables"."taggable_type" = ?
and `taggables`.`tag_id` in (select `branch`.`tag_id` from (with recursive branch (tag_id, step) as (select top.tag_id, 1 from content_terms top join tags on tags.id = top.tag_id where top.kind = ?
and top.slug = ?
and tags.type = ?
union all
select below.tag_id, branch.step + 1 from content_terms below join branch on below.parent_id = branch.tag_id join tags on tags.id = below.tag_id where branch.step < ?
and tags.type = ?) select tag_id from branch) branch)) order by `content_entries`.`published_at` desc, `content_entries`.`id` desc

-- published, all of a category with few
select `id`, `type`, `title`, `slug`, `public_slug`, `excerpt`, `status`, `trashed_status`, `author_id`, `parent_id`, `menu_order`, `featured_media`, `published_at`, `month`, `created_at`, `updated_at`, `body` from content_entries not indexed where content_entries.id in (select `content_entries`.`id` as `entry_id` from content_entries not indexed where (content_entries.id in (select distinct `taggables`.`taggable_id` as `entry_id` from (select `branch`.`tag_id` from (with recursive branch (tag_id, step) as (select top.tag_id, 1 from content_terms top join tags on tags.id = top.tag_id where top.kind = ?
and top.slug = ?
and tags.type = ?
union all
select below.tag_id, branch.step + 1 from content_terms below join branch on below.parent_id = branch.tag_id join tags on tags.id = below.tag_id where branch.step < ?
and tags.type = ?) select tag_id from branch) branch) terms cross join `taggables` where `taggables`.`tag_id` = `terms`.`tag_id`
and +"taggables"."taggable_type" = ?))
and ((type = 'post'
and type glob +'post'))
and ((status = 'publish'
and status glob +'publish'))
and ((typeof(type) = 'text'
and typeof(title) = 'text'
and typeof(slug) = 'text'
and typeof(body) = 'text'
and typeof(excerpt) = 'text'
and typeof(status) = 'text'
and typeof(author_id) = 'integer'
and typeof(menu_order) = 'integer'
and typeof(month) = 'integer'
and menu_order between -2147483648
and 2147483647
and month between -2147483648
and 2147483647
and typeof(public_slug) in ('text', 'null')
and typeof(trashed_status) in ('text', 'null')
and typeof(parent_id) in ('integer', 'null')
and typeof(featured_media) in ('integer', 'null')))
and (((+status = 'draft'
and +status glob +'draft'))
or ((+status = 'pending'
and +status glob +'pending'))
or ((+status = 'publish'
and +status glob +'publish'))
or ((+status = 'trash'
and +status glob +'trash')))
and (`content_entries`.`trashed_status` is null
or ((trashed_status = 'draft'
and trashed_status glob +'draft'))
or ((trashed_status = 'pending'
and trashed_status glob +'pending'))
or ((trashed_status = 'publish'
and trashed_status glob +'publish'))
or ((trashed_status = 'trash'
and trashed_status glob +'trash')))
and (not ((status = 'publish'
and status glob +'publish'))
or `content_entries`.`public_slug` is not null)
and ((typeof(published_at) = 'text'
and (published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', published_at) is substr(published_at, 1, 19)))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((typeof(created_at) = 'text'
and (created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', created_at) is substr(created_at, 1, 19)))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((typeof(updated_at) = 'text'
and (updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', updated_at) is substr(updated_at, 1, 19)))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?
and `content_entries`.`published_at` <= ? order by `content_entries`.`published_at` desc, `content_entries`.`id` desc)

-- published, counted in a category
select count(*) as `aggregate` from `content_entries` where `content_entries`.`id` in (select `taggables`.`taggable_id` from `taggables` where +"taggables"."taggable_type" = ?
and `taggables`.`tag_id` in (select `branch`.`tag_id` from (with recursive branch (tag_id, step) as (select top.tag_id, 1 from content_terms top join tags on tags.id = top.tag_id where top.kind = ?
and top.slug = ?
and tags.type = ?
union all
select below.tag_id, branch.step + 1 from content_terms below join branch on below.parent_id = branch.tag_id join tags on tags.id = below.tag_id where branch.step < ?
and tags.type = ?) select tag_id from branch) branch))
and ((type = 'post'
and type glob +'post'))
and ((status = 'publish'
and status glob +'publish'))
and ((typeof(type) = 'text'
and typeof(title) = 'text'
and typeof(slug) = 'text'
and typeof(body) = 'text'
and typeof(excerpt) = 'text'
and typeof(status) = 'text'
and typeof(author_id) = 'integer'
and typeof(menu_order) = 'integer'
and typeof(month) = 'integer'
and menu_order between -2147483648
and 2147483647
and month between -2147483648
and 2147483647
and typeof(public_slug) in ('text', 'null')
and typeof(trashed_status) in ('text', 'null')
and typeof(parent_id) in ('integer', 'null')
and typeof(featured_media) in ('integer', 'null')))
and (((+status = 'draft'
and +status glob +'draft'))
or ((+status = 'pending'
and +status glob +'pending'))
or ((+status = 'publish'
and +status glob +'publish'))
or ((+status = 'trash'
and +status glob +'trash')))
and (`content_entries`.`trashed_status` is null
or ((trashed_status = 'draft'
and trashed_status glob +'draft'))
or ((trashed_status = 'pending'
and trashed_status glob +'pending'))
or ((trashed_status = 'publish'
and trashed_status glob +'publish'))
or ((trashed_status = 'trash'
and trashed_status glob +'trash')))
and (not ((status = 'publish'
and status glob +'publish'))
or `content_entries`.`public_slug` is not null)
and ((typeof(published_at) = 'text'
and (published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', published_at) is substr(published_at, 1, 19)))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((typeof(created_at) = 'text'
and (created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', created_at) is substr(created_at, 1, 19)))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((typeof(updated_at) = 'text'
and (updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', updated_at) is substr(updated_at, 1, 19)))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?
and `content_entries`.`published_at` <= ?

-- published, narrowed by the site
select `content_entries`.`id`, `content_entries`.`type`, `content_entries`.`title`, `content_entries`.`slug`, `content_entries`.`public_slug`, `content_entries`.`body`, `content_entries`.`excerpt`, `content_entries`.`status`, `content_entries`.`trashed_status`, `content_entries`.`author_id`, `content_entries`.`parent_id`, `content_entries`.`menu_order`, `content_entries`.`featured_media`, `content_entries`.`published_at`, `content_entries`.`month`, `content_entries`.`created_at`, `content_entries`.`updated_at` from `content_entries` where ((type = 'post'
and type glob +'post'))
and ((status = 'publish'
and status glob +'publish'))
and ((typeof(type) = 'text'
and typeof(title) = 'text'
and typeof(slug) = 'text'
and typeof(body) = 'text'
and typeof(excerpt) = 'text'
and typeof(status) = 'text'
and typeof(author_id) = 'integer'
and typeof(menu_order) = 'integer'
and typeof(month) = 'integer'
and menu_order between -2147483648
and 2147483647
and month between -2147483648
and 2147483647
and typeof(public_slug) in ('text', 'null')
and typeof(trashed_status) in ('text', 'null')
and typeof(parent_id) in ('integer', 'null')
and typeof(featured_media) in ('integer', 'null')))
and (((+status = 'draft'
and +status glob +'draft'))
or ((+status = 'pending'
and +status glob +'pending'))
or ((+status = 'publish'
and +status glob +'publish'))
or ((+status = 'trash'
and +status glob +'trash')))
and (`content_entries`.`trashed_status` is null
or ((trashed_status = 'draft'
and trashed_status glob +'draft'))
or ((trashed_status = 'pending'
and trashed_status glob +'pending'))
or ((trashed_status = 'publish'
and trashed_status glob +'publish'))
or ((trashed_status = 'trash'
and trashed_status glob +'trash')))
and (not ((status = 'publish'
and status glob +'publish'))
or `content_entries`.`public_slug` is not null)
and ((typeof(published_at) = 'text'
and (published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', published_at) is substr(published_at, 1, 19)))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((typeof(created_at) = 'text'
and (created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', created_at) is substr(created_at, 1, 19)))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((typeof(updated_at) = 'text'
and (updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', updated_at) is substr(updated_at, 1, 19)))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?
and `content_entries`.`published_at` <= ?
and `content_entries`.`author_id` = ? order by `content_entries`.`published_at` desc, `content_entries`.`id` desc limit 10

-- published, counted
select count(*) as `aggregate` from `content_entries` where ((type = 'post'
and type glob +'post'))
and ((status = 'publish'
and status glob +'publish'))
and ((typeof(type) = 'text'
and typeof(title) = 'text'
and typeof(slug) = 'text'
and typeof(body) = 'text'
and typeof(excerpt) = 'text'
and typeof(status) = 'text'
and typeof(author_id) = 'integer'
and typeof(menu_order) = 'integer'
and typeof(month) = 'integer'
and menu_order between -2147483648
and 2147483647
and month between -2147483648
and 2147483647
and typeof(public_slug) in ('text', 'null')
and typeof(trashed_status) in ('text', 'null')
and typeof(parent_id) in ('integer', 'null')
and typeof(featured_media) in ('integer', 'null')))
and (((+status = 'draft'
and +status glob +'draft'))
or ((+status = 'pending'
and +status glob +'pending'))
or ((+status = 'publish'
and +status glob +'publish'))
or ((+status = 'trash'
and +status glob +'trash')))
and (`content_entries`.`trashed_status` is null
or ((trashed_status = 'draft'
and trashed_status glob +'draft'))
or ((trashed_status = 'pending'
and trashed_status glob +'pending'))
or ((trashed_status = 'publish'
and trashed_status glob +'publish'))
or ((trashed_status = 'trash'
and trashed_status glob +'trash')))
and (not ((status = 'publish'
and status glob +'publish'))
or `content_entries`.`public_slug` is not null)
and ((typeof(published_at) = 'text'
and (published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', published_at) is substr(published_at, 1, 19)))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((typeof(created_at) = 'text'
and (created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', created_at) is substr(created_at, 1, 19)))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((typeof(updated_at) = 'text'
and (updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', updated_at) is substr(updated_at, 1, 19)))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?
and `content_entries`.`published_at` <= ?

-- the tags most posts have
select `tags`.`id`, `tags`.`name`, `content_terms`.`slug`, `content_terms`.`description`, `content_terms`.`parent_id` from `content_terms` inner join `tags` on `tags`.`id` = `content_terms`.`tag_id` inner join (select `counted`.`tag_id`, `counted`.`posts` from (select `taggables`.`tag_id` as `tag_id`, count(*) as `posts` from `taggables` inner join `content_entries` on `content_entries`.`id` = `taggables`.`taggable_id` where `taggables`.`taggable_type` = ?
and ((type = 'post'
and type glob +'post'))
and ((status = 'publish'
and status glob +'publish'))
and ((typeof(type) = 'text'
and typeof(title) = 'text'
and typeof(slug) = 'text'
and typeof(body) = 'text'
and typeof(excerpt) = 'text'
and typeof(status) = 'text'
and typeof(author_id) = 'integer'
and typeof(menu_order) = 'integer'
and typeof(month) = 'integer'
and menu_order between -2147483648
and 2147483647
and month between -2147483648
and 2147483647
and typeof(public_slug) in ('text', 'null')
and typeof(trashed_status) in ('text', 'null')
and typeof(parent_id) in ('integer', 'null')
and typeof(featured_media) in ('integer', 'null')))
and (((+status = 'draft'
and +status glob +'draft'))
or ((+status = 'pending'
and +status glob +'pending'))
or ((+status = 'publish'
and +status glob +'publish'))
or ((+status = 'trash'
and +status glob +'trash')))
and (`content_entries`.`trashed_status` is null
or ((trashed_status = 'draft'
and trashed_status glob +'draft'))
or ((trashed_status = 'pending'
and trashed_status glob +'pending'))
or ((trashed_status = 'publish'
and trashed_status glob +'publish'))
or ((trashed_status = 'trash'
and trashed_status glob +'trash')))
and (not ((status = 'publish'
and status glob +'publish'))
or `content_entries`.`public_slug` is not null)
and ((typeof(published_at) = 'text'
and (published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', published_at) is substr(published_at, 1, 19)))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((typeof(created_at) = 'text'
and (created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', created_at) is substr(created_at, 1, 19)))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((typeof(updated_at) = 'text'
and (updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', updated_at) is substr(updated_at, 1, 19)))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?
and `content_entries`.`published_at` <= ? group by `taggables`.`tag_id`) as `counted` inner join `tags` on `tags`.`id` = `counted`.`tag_id` where `tags`.`type` = ? order by `counted`.`posts` desc, `counted`.`tag_id` asc limit 45) as `used` on `used`.`tag_id` = `content_terms`.`tag_id` where `content_terms`.`kind` = ?
and `tags`.`type` = ?

-- next_to
select * from (select `id`, `title`, `public_slug`, `excerpt`, `author_id`, `parent_id`, `menu_order`, `featured_media`, `published_at`, `updated_at`, `type` as `kind`, ? as `side` from `content_entries` where ((type = 'post'
and type glob +'post'))
and ((status = 'publish'
and status glob +'publish'))
and ((typeof(type) = 'text'
and typeof(title) = 'text'
and typeof(slug) = 'text'
and typeof(body) = 'text'
and typeof(excerpt) = 'text'
and typeof(status) = 'text'
and typeof(author_id) = 'integer'
and typeof(menu_order) = 'integer'
and typeof(month) = 'integer'
and menu_order between -2147483648
and 2147483647
and month between -2147483648
and 2147483647
and typeof(public_slug) in ('text', 'null')
and typeof(trashed_status) in ('text', 'null')
and typeof(parent_id) in ('integer', 'null')
and typeof(featured_media) in ('integer', 'null')))
and (((+status = 'draft'
and +status glob +'draft'))
or ((+status = 'pending'
and +status glob +'pending'))
or ((+status = 'publish'
and +status glob +'publish'))
or ((+status = 'trash'
and +status glob +'trash')))
and (`content_entries`.`trashed_status` is null
or ((trashed_status = 'draft'
and trashed_status glob +'draft'))
or ((trashed_status = 'pending'
and trashed_status glob +'pending'))
or ((trashed_status = 'publish'
and trashed_status glob +'publish'))
or ((trashed_status = 'trash'
and trashed_status glob +'trash')))
and (not ((status = 'publish'
and status glob +'publish'))
or `content_entries`.`public_slug` is not null)
and ((typeof(published_at) = 'text'
and (published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', published_at) is substr(published_at, 1, 19)))
and +published_at >= ?
and +published_at <= ?
and ((typeof(created_at) = 'text'
and (created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', created_at) is substr(created_at, 1, 19)))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((typeof(updated_at) = 'text'
and (updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', updated_at) is substr(updated_at, 1, 19)))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?
and `content_entries`.`id` <> ?
and `content_entries`.`published_at` = +?
and `content_entries`.`published_at` <= ?
and `content_entries`.`id` < ? order by `content_entries`.`id` desc limit 1)
union all
select * from (select `id`, `title`, `public_slug`, `excerpt`, `author_id`, `parent_id`, `menu_order`, `featured_media`, `published_at`, `updated_at`, `type` as `kind`, ? as `side` from `content_entries` where ((type = 'post'
and type glob +'post'))
and ((status = 'publish'
and status glob +'publish'))
and ((typeof(type) = 'text'
and typeof(title) = 'text'
and typeof(slug) = 'text'
and typeof(body) = 'text'
and typeof(excerpt) = 'text'
and typeof(status) = 'text'
and typeof(author_id) = 'integer'
and typeof(menu_order) = 'integer'
and typeof(month) = 'integer'
and menu_order between -2147483648
and 2147483647
and month between -2147483648
and 2147483647
and typeof(public_slug) in ('text', 'null')
and typeof(trashed_status) in ('text', 'null')
and typeof(parent_id) in ('integer', 'null')
and typeof(featured_media) in ('integer', 'null')))
and (((+status = 'draft'
and +status glob +'draft'))
or ((+status = 'pending'
and +status glob +'pending'))
or ((+status = 'publish'
and +status glob +'publish'))
or ((+status = 'trash'
and +status glob +'trash')))
and (`content_entries`.`trashed_status` is null
or ((trashed_status = 'draft'
and trashed_status glob +'draft'))
or ((trashed_status = 'pending'
and trashed_status glob +'pending'))
or ((trashed_status = 'publish'
and trashed_status glob +'publish'))
or ((trashed_status = 'trash'
and trashed_status glob +'trash')))
and (not ((status = 'publish'
and status glob +'publish'))
or `content_entries`.`public_slug` is not null)
and ((typeof(published_at) = 'text'
and (published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', published_at) is substr(published_at, 1, 19)))
and +published_at >= ?
and +published_at <= ?
and ((typeof(created_at) = 'text'
and (created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', created_at) is substr(created_at, 1, 19)))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((typeof(updated_at) = 'text'
and (updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', updated_at) is substr(updated_at, 1, 19)))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?
and `content_entries`.`id` <> ?
and `content_entries`.`published_at` = (select `content_entries`.`published_at` from `content_entries` where ((type = 'post'
and type glob +'post'))
and ((status = 'publish'
and status glob +'publish'))
and ((typeof(type) = 'text'
and typeof(title) = 'text'
and typeof(slug) = 'text'
and typeof(body) = 'text'
and typeof(excerpt) = 'text'
and typeof(status) = 'text'
and typeof(author_id) = 'integer'
and typeof(menu_order) = 'integer'
and typeof(month) = 'integer'
and menu_order between -2147483648
and 2147483647
and month between -2147483648
and 2147483647
and typeof(public_slug) in ('text', 'null')
and typeof(trashed_status) in ('text', 'null')
and typeof(parent_id) in ('integer', 'null')
and typeof(featured_media) in ('integer', 'null')))
and (((+status = 'draft'
and +status glob +'draft'))
or ((+status = 'pending'
and +status glob +'pending'))
or ((+status = 'publish'
and +status glob +'publish'))
or ((+status = 'trash'
and +status glob +'trash')))
and (`content_entries`.`trashed_status` is null
or ((trashed_status = 'draft'
and trashed_status glob +'draft'))
or ((trashed_status = 'pending'
and trashed_status glob +'pending'))
or ((trashed_status = 'publish'
and trashed_status glob +'publish'))
or ((trashed_status = 'trash'
and trashed_status glob +'trash')))
and (not ((status = 'publish'
and status glob +'publish'))
or `content_entries`.`public_slug` is not null)
and ((typeof(published_at) = 'text'
and (published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', published_at) is substr(published_at, 1, 19)))
and +published_at >= ?
and +published_at <= ?
and ((typeof(created_at) = 'text'
and (created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', created_at) is substr(created_at, 1, 19)))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((typeof(updated_at) = 'text'
and (updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', updated_at) is substr(updated_at, 1, 19)))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?
and `content_entries`.`id` <> ?
and `content_entries`.`published_at` < ? order by `content_entries`.`published_at` desc limit 1) order by `content_entries`.`id` desc limit 1)
union all
select * from (select `id`, `title`, `public_slug`, `excerpt`, `author_id`, `parent_id`, `menu_order`, `featured_media`, `published_at`, `updated_at`, `type` as `kind`, ? as `side` from `content_entries` where ((type = 'post'
and type glob +'post'))
and ((status = 'publish'
and status glob +'publish'))
and ((typeof(type) = 'text'
and typeof(title) = 'text'
and typeof(slug) = 'text'
and typeof(body) = 'text'
and typeof(excerpt) = 'text'
and typeof(status) = 'text'
and typeof(author_id) = 'integer'
and typeof(menu_order) = 'integer'
and typeof(month) = 'integer'
and menu_order between -2147483648
and 2147483647
and month between -2147483648
and 2147483647
and typeof(public_slug) in ('text', 'null')
and typeof(trashed_status) in ('text', 'null')
and typeof(parent_id) in ('integer', 'null')
and typeof(featured_media) in ('integer', 'null')))
and (((+status = 'draft'
and +status glob +'draft'))
or ((+status = 'pending'
and +status glob +'pending'))
or ((+status = 'publish'
and +status glob +'publish'))
or ((+status = 'trash'
and +status glob +'trash')))
and (`content_entries`.`trashed_status` is null
or ((trashed_status = 'draft'
and trashed_status glob +'draft'))
or ((trashed_status = 'pending'
and trashed_status glob +'pending'))
or ((trashed_status = 'publish'
and trashed_status glob +'publish'))
or ((trashed_status = 'trash'
and trashed_status glob +'trash')))
and (not ((status = 'publish'
and status glob +'publish'))
or `content_entries`.`public_slug` is not null)
and ((typeof(published_at) = 'text'
and (published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', published_at) is substr(published_at, 1, 19)))
and +published_at >= ?
and +published_at <= ?
and ((typeof(created_at) = 'text'
and (created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', created_at) is substr(created_at, 1, 19)))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((typeof(updated_at) = 'text'
and (updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', updated_at) is substr(updated_at, 1, 19)))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?
and `content_entries`.`id` <> ?
and `content_entries`.`published_at` = +?
and `content_entries`.`published_at` <= ?
and `content_entries`.`id` > ? order by `content_entries`.`id` asc limit 1)
union all
select * from (select `id`, `title`, `public_slug`, `excerpt`, `author_id`, `parent_id`, `menu_order`, `featured_media`, `published_at`, `updated_at`, `type` as `kind`, ? as `side` from `content_entries` where ((type = 'post'
and type glob +'post'))
and ((status = 'publish'
and status glob +'publish'))
and ((typeof(type) = 'text'
and typeof(title) = 'text'
and typeof(slug) = 'text'
and typeof(body) = 'text'
and typeof(excerpt) = 'text'
and typeof(status) = 'text'
and typeof(author_id) = 'integer'
and typeof(menu_order) = 'integer'
and typeof(month) = 'integer'
and menu_order between -2147483648
and 2147483647
and month between -2147483648
and 2147483647
and typeof(public_slug) in ('text', 'null')
and typeof(trashed_status) in ('text', 'null')
and typeof(parent_id) in ('integer', 'null')
and typeof(featured_media) in ('integer', 'null')))
and (((+status = 'draft'
and +status glob +'draft'))
or ((+status = 'pending'
and +status glob +'pending'))
or ((+status = 'publish'
and +status glob +'publish'))
or ((+status = 'trash'
and +status glob +'trash')))
and (`content_entries`.`trashed_status` is null
or ((trashed_status = 'draft'
and trashed_status glob +'draft'))
or ((trashed_status = 'pending'
and trashed_status glob +'pending'))
or ((trashed_status = 'publish'
and trashed_status glob +'publish'))
or ((trashed_status = 'trash'
and trashed_status glob +'trash')))
and (not ((status = 'publish'
and status glob +'publish'))
or `content_entries`.`public_slug` is not null)
and ((typeof(published_at) = 'text'
and (published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', published_at) is substr(published_at, 1, 19)))
and +published_at >= ?
and +published_at <= ?
and ((typeof(created_at) = 'text'
and (created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', created_at) is substr(created_at, 1, 19)))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((typeof(updated_at) = 'text'
and (updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', updated_at) is substr(updated_at, 1, 19)))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?
and `content_entries`.`id` <> ?
and `content_entries`.`published_at` = (select `content_entries`.`published_at` from `content_entries` where ((type = 'post'
and type glob +'post'))
and ((status = 'publish'
and status glob +'publish'))
and ((typeof(type) = 'text'
and typeof(title) = 'text'
and typeof(slug) = 'text'
and typeof(body) = 'text'
and typeof(excerpt) = 'text'
and typeof(status) = 'text'
and typeof(author_id) = 'integer'
and typeof(menu_order) = 'integer'
and typeof(month) = 'integer'
and menu_order between -2147483648
and 2147483647
and month between -2147483648
and 2147483647
and typeof(public_slug) in ('text', 'null')
and typeof(trashed_status) in ('text', 'null')
and typeof(parent_id) in ('integer', 'null')
and typeof(featured_media) in ('integer', 'null')))
and (((+status = 'draft'
and +status glob +'draft'))
or ((+status = 'pending'
and +status glob +'pending'))
or ((+status = 'publish'
and +status glob +'publish'))
or ((+status = 'trash'
and +status glob +'trash')))
and (`content_entries`.`trashed_status` is null
or ((trashed_status = 'draft'
and trashed_status glob +'draft'))
or ((trashed_status = 'pending'
and trashed_status glob +'pending'))
or ((trashed_status = 'publish'
and trashed_status glob +'publish'))
or ((trashed_status = 'trash'
and trashed_status glob +'trash')))
and (not ((status = 'publish'
and status glob +'publish'))
or `content_entries`.`public_slug` is not null)
and ((typeof(published_at) = 'text'
and (published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', published_at) is substr(published_at, 1, 19)))
and +published_at >= ?
and +published_at <= ?
and ((typeof(created_at) = 'text'
and (created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', created_at) is substr(created_at, 1, 19)))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((typeof(updated_at) = 'text'
and (updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', updated_at) is substr(updated_at, 1, 19)))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?
and `content_entries`.`id` <> ?
and `content_entries`.`published_at` > ?
and `content_entries`.`published_at` <= ? order by `content_entries`.`published_at` asc limit 1) order by `content_entries`.`id` asc limit 1)

-- the list of posts, for an administrator
select `id`, `title`, `status`, `trashed_status`, `author_id`, `published_at`, `updated_at`, `public_slug`, `parent_id`, `menu_order`, (((typeof(type) = 'text'
and typeof(title) = 'text'
and typeof(slug) = 'text'
and typeof(body) = 'text'
and typeof(excerpt) = 'text'
and typeof(status) = 'text'
and typeof(author_id) = 'integer'
and typeof(menu_order) = 'integer'
and typeof(month) = 'integer'
and menu_order between -2147483648
and 2147483647
and month between -2147483648
and 2147483647
and typeof(public_slug) in ('text', 'null')
and typeof(trashed_status) in ('text', 'null')
and typeof(parent_id) in ('integer', 'null')
and typeof(featured_media) in ('integer', 'null')))
and (((+status = 'draft'
and +status glob +'draft'))
or ((+status = 'pending'
and +status glob +'pending'))
or ((+status = 'publish'
and +status glob +'publish'))
or ((+status = 'trash'
and +status glob +'trash')))
and (`content_entries`.`trashed_status` is null
or ((trashed_status = 'draft'
and trashed_status glob +'draft'))
or ((trashed_status = 'pending'
and trashed_status glob +'pending'))
or ((trashed_status = 'publish'
and trashed_status glob +'publish'))
or ((trashed_status = 'trash'
and trashed_status glob +'trash')))
and (not ((status = 'publish'
and status glob +'publish'))
or `content_entries`.`public_slug` is not null)
and ((typeof(published_at) = 'text'
and (published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', published_at) is substr(published_at, 1, 19)))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((typeof(created_at) = 'text'
and (created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', created_at) is substr(created_at, 1, 19)))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((typeof(updated_at) = 'text'
and (updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', updated_at) is substr(updated_at, 1, 19)))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?) as `known` from `content_entries` where ((type = 'post'
and type glob +'post'))
and not (((status = 'trash'
and status glob +'trash'))
and ((typeof(type) = 'text'
and typeof(title) = 'text'
and typeof(slug) = 'text'
and typeof(body) = 'text'
and typeof(excerpt) = 'text'
and typeof(status) = 'text'
and typeof(author_id) = 'integer'
and typeof(menu_order) = 'integer'
and typeof(month) = 'integer'
and menu_order between -2147483648
and 2147483647
and month between -2147483648
and 2147483647
and typeof(public_slug) in ('text', 'null')
and typeof(trashed_status) in ('text', 'null')
and typeof(parent_id) in ('integer', 'null')
and typeof(featured_media) in ('integer', 'null')))
and (((+status = 'draft'
and +status glob +'draft'))
or ((+status = 'pending'
and +status glob +'pending'))
or ((+status = 'publish'
and +status glob +'publish'))
or ((+status = 'trash'
and +status glob +'trash')))
and (`content_entries`.`trashed_status` is null
or ((trashed_status = 'draft'
and trashed_status glob +'draft'))
or ((trashed_status = 'pending'
and trashed_status glob +'pending'))
or ((trashed_status = 'publish'
and trashed_status glob +'publish'))
or ((trashed_status = 'trash'
and trashed_status glob +'trash')))
and (not ((status = 'publish'
and status glob +'publish'))
or `content_entries`.`public_slug` is not null)
and ((typeof(published_at) = 'text'
and (published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', published_at) is substr(published_at, 1, 19)))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((typeof(created_at) = 'text'
and (created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', created_at) is substr(created_at, 1, 19)))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((typeof(updated_at) = 'text'
and (updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', updated_at) is substr(updated_at, 1, 19)))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?) order by `content_entries`.`published_at` desc, `content_entries`.`id` desc limit 20 offset 0

-- the drafts, for an administrator
select `id`, `title`, `status`, `trashed_status`, `author_id`, `published_at`, `updated_at`, `public_slug`, `parent_id`, `menu_order`, (((typeof(type) = 'text'
and typeof(title) = 'text'
and typeof(slug) = 'text'
and typeof(body) = 'text'
and typeof(excerpt) = 'text'
and typeof(status) = 'text'
and typeof(author_id) = 'integer'
and typeof(menu_order) = 'integer'
and typeof(month) = 'integer'
and menu_order between -2147483648
and 2147483647
and month between -2147483648
and 2147483647
and typeof(public_slug) in ('text', 'null')
and typeof(trashed_status) in ('text', 'null')
and typeof(parent_id) in ('integer', 'null')
and typeof(featured_media) in ('integer', 'null')))
and (((+status = 'draft'
and +status glob +'draft'))
or ((+status = 'pending'
and +status glob +'pending'))
or ((+status = 'publish'
and +status glob +'publish'))
or ((+status = 'trash'
and +status glob +'trash')))
and (`content_entries`.`trashed_status` is null
or ((trashed_status = 'draft'
and trashed_status glob +'draft'))
or ((trashed_status = 'pending'
and trashed_status glob +'pending'))
or ((trashed_status = 'publish'
and trashed_status glob +'publish'))
or ((trashed_status = 'trash'
and trashed_status glob +'trash')))
and (not ((status = 'publish'
and status glob +'publish'))
or `content_entries`.`public_slug` is not null)
and ((typeof(published_at) = 'text'
and (published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', published_at) is substr(published_at, 1, 19)))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((typeof(created_at) = 'text'
and (created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', created_at) is substr(created_at, 1, 19)))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((typeof(updated_at) = 'text'
and (updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', updated_at) is substr(updated_at, 1, 19)))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?) as `known` from `content_entries` where ((type = 'post'
and type glob +'post'))
and ((((status = 'draft'
and status glob +'draft'))
and ((typeof(type) = 'text'
and typeof(title) = 'text'
and typeof(slug) = 'text'
and typeof(body) = 'text'
and typeof(excerpt) = 'text'
and typeof(status) = 'text'
and typeof(author_id) = 'integer'
and typeof(menu_order) = 'integer'
and typeof(month) = 'integer'
and menu_order between -2147483648
and 2147483647
and month between -2147483648
and 2147483647
and typeof(public_slug) in ('text', 'null')
and typeof(trashed_status) in ('text', 'null')
and typeof(parent_id) in ('integer', 'null')
and typeof(featured_media) in ('integer', 'null')))
and (((+status = 'draft'
and +status glob +'draft'))
or ((+status = 'pending'
and +status glob +'pending'))
or ((+status = 'publish'
and +status glob +'publish'))
or ((+status = 'trash'
and +status glob +'trash')))
and (`content_entries`.`trashed_status` is null
or ((trashed_status = 'draft'
and trashed_status glob +'draft'))
or ((trashed_status = 'pending'
and trashed_status glob +'pending'))
or ((trashed_status = 'publish'
and trashed_status glob +'publish'))
or ((trashed_status = 'trash'
and trashed_status glob +'trash')))
and (not ((status = 'publish'
and status glob +'publish'))
or `content_entries`.`public_slug` is not null)
and ((typeof(published_at) = 'text'
and (published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', published_at) is substr(published_at, 1, 19)))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((typeof(created_at) = 'text'
and (created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', created_at) is substr(created_at, 1, 19)))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((typeof(updated_at) = 'text'
and (updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', updated_at) is substr(updated_at, 1, 19)))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?)
or not (((typeof(type) = 'text'
and typeof(title) = 'text'
and typeof(slug) = 'text'
and typeof(body) = 'text'
and typeof(excerpt) = 'text'
and typeof(status) = 'text'
and typeof(author_id) = 'integer'
and typeof(menu_order) = 'integer'
and typeof(month) = 'integer'
and menu_order between -2147483648
and 2147483647
and month between -2147483648
and 2147483647
and typeof(public_slug) in ('text', 'null')
and typeof(trashed_status) in ('text', 'null')
and typeof(parent_id) in ('integer', 'null')
and typeof(featured_media) in ('integer', 'null')))
and (((+status = 'draft'
and +status glob +'draft'))
or ((+status = 'pending'
and +status glob +'pending'))
or ((+status = 'publish'
and +status glob +'publish'))
or ((+status = 'trash'
and +status glob +'trash')))
and (`content_entries`.`trashed_status` is null
or ((trashed_status = 'draft'
and trashed_status glob +'draft'))
or ((trashed_status = 'pending'
and trashed_status glob +'pending'))
or ((trashed_status = 'publish'
and trashed_status glob +'publish'))
or ((trashed_status = 'trash'
and trashed_status glob +'trash')))
and (not ((status = 'publish'
and status glob +'publish'))
or `content_entries`.`public_slug` is not null)
and ((typeof(published_at) = 'text'
and (published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', published_at) is substr(published_at, 1, 19)))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((typeof(created_at) = 'text'
and (created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', created_at) is substr(created_at, 1, 19)))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((typeof(updated_at) = 'text'
and (updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', updated_at) is substr(updated_at, 1, 19)))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?)) order by `content_entries`.`published_at` desc, `content_entries`.`id` desc limit 20 offset 0

-- the list of posts, for a contributor
select `id`, `title`, `status`, `trashed_status`, `author_id`, `published_at`, `updated_at`, `public_slug`, `parent_id`, `menu_order`, (((typeof(type) = 'text'
and typeof(title) = 'text'
and typeof(slug) = 'text'
and typeof(body) = 'text'
and typeof(excerpt) = 'text'
and typeof(status) = 'text'
and typeof(author_id) = 'integer'
and typeof(menu_order) = 'integer'
and typeof(month) = 'integer'
and menu_order between -2147483648
and 2147483647
and month between -2147483648
and 2147483647
and typeof(public_slug) in ('text', 'null')
and typeof(trashed_status) in ('text', 'null')
and typeof(parent_id) in ('integer', 'null')
and typeof(featured_media) in ('integer', 'null')))
and (((+status = 'draft'
and +status glob +'draft'))
or ((+status = 'pending'
and +status glob +'pending'))
or ((+status = 'publish'
and +status glob +'publish'))
or ((+status = 'trash'
and +status glob +'trash')))
and (`content_entries`.`trashed_status` is null
or ((trashed_status = 'draft'
and trashed_status glob +'draft'))
or ((trashed_status = 'pending'
and trashed_status glob +'pending'))
or ((trashed_status = 'publish'
and trashed_status glob +'publish'))
or ((trashed_status = 'trash'
and trashed_status glob +'trash')))
and (not ((status = 'publish'
and status glob +'publish'))
or `content_entries`.`public_slug` is not null)
and ((typeof(published_at) = 'text'
and (published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', published_at) is substr(published_at, 1, 19)))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((typeof(created_at) = 'text'
and (created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', created_at) is substr(created_at, 1, 19)))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((typeof(updated_at) = 'text'
and (updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', updated_at) is substr(updated_at, 1, 19)))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?) as `known` from `content_entries` where ((type = 'post'
and type glob +'post'))
and not (((status = 'trash'
and status glob +'trash'))
and ((typeof(type) = 'text'
and typeof(title) = 'text'
and typeof(slug) = 'text'
and typeof(body) = 'text'
and typeof(excerpt) = 'text'
and typeof(status) = 'text'
and typeof(author_id) = 'integer'
and typeof(menu_order) = 'integer'
and typeof(month) = 'integer'
and menu_order between -2147483648
and 2147483647
and month between -2147483648
and 2147483647
and typeof(public_slug) in ('text', 'null')
and typeof(trashed_status) in ('text', 'null')
and typeof(parent_id) in ('integer', 'null')
and typeof(featured_media) in ('integer', 'null')))
and (((+status = 'draft'
and +status glob +'draft'))
or ((+status = 'pending'
and +status glob +'pending'))
or ((+status = 'publish'
and +status glob +'publish'))
or ((+status = 'trash'
and +status glob +'trash')))
and (`content_entries`.`trashed_status` is null
or ((trashed_status = 'draft'
and trashed_status glob +'draft'))
or ((trashed_status = 'pending'
and trashed_status glob +'pending'))
or ((trashed_status = 'publish'
and trashed_status glob +'publish'))
or ((trashed_status = 'trash'
and trashed_status glob +'trash')))
and (not ((status = 'publish'
and status glob +'publish'))
or `content_entries`.`public_slug` is not null)
and ((typeof(published_at) = 'text'
and (published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', published_at) is substr(published_at, 1, 19)))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((typeof(created_at) = 'text'
and (created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', created_at) is substr(created_at, 1, 19)))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((typeof(updated_at) = 'text'
and (updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', updated_at) is substr(updated_at, 1, 19)))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?)
and (`content_entries`.`author_id` = ?
or (((status = 'publish'
and status glob +'publish'))
and `content_entries`.`published_at` <= ?))
and ((typeof(type) = 'text'
and typeof(title) = 'text'
and typeof(slug) = 'text'
and typeof(body) = 'text'
and typeof(excerpt) = 'text'
and typeof(status) = 'text'
and typeof(author_id) = 'integer'
and typeof(menu_order) = 'integer'
and typeof(month) = 'integer'
and menu_order between -2147483648
and 2147483647
and month between -2147483648
and 2147483647
and typeof(public_slug) in ('text', 'null')
and typeof(trashed_status) in ('text', 'null')
and typeof(parent_id) in ('integer', 'null')
and typeof(featured_media) in ('integer', 'null')))
and (((+status = 'draft'
and +status glob +'draft'))
or ((+status = 'pending'
and +status glob +'pending'))
or ((+status = 'publish'
and +status glob +'publish'))
or ((+status = 'trash'
and +status glob +'trash')))
and (`content_entries`.`trashed_status` is null
or ((trashed_status = 'draft'
and trashed_status glob +'draft'))
or ((trashed_status = 'pending'
and trashed_status glob +'pending'))
or ((trashed_status = 'publish'
and trashed_status glob +'publish'))
or ((trashed_status = 'trash'
and trashed_status glob +'trash')))
and (not ((status = 'publish'
and status glob +'publish'))
or `content_entries`.`public_slug` is not null)
and ((typeof(published_at) = 'text'
and (published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', published_at) is substr(published_at, 1, 19)))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((typeof(created_at) = 'text'
and (created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', created_at) is substr(created_at, 1, 19)))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((typeof(updated_at) = 'text'
and (updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', updated_at) is substr(updated_at, 1, 19)))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ? order by `content_entries`.`published_at` desc, `content_entries`.`id` desc limit 20 offset 0

-- the Trash, for a contributor
select `id`, `title`, `status`, `trashed_status`, `author_id`, `published_at`, `updated_at`, `public_slug`, `parent_id`, `menu_order`, (((typeof(type) = 'text'
and typeof(title) = 'text'
and typeof(slug) = 'text'
and typeof(body) = 'text'
and typeof(excerpt) = 'text'
and typeof(status) = 'text'
and typeof(author_id) = 'integer'
and typeof(menu_order) = 'integer'
and typeof(month) = 'integer'
and menu_order between -2147483648
and 2147483647
and month between -2147483648
and 2147483647
and typeof(public_slug) in ('text', 'null')
and typeof(trashed_status) in ('text', 'null')
and typeof(parent_id) in ('integer', 'null')
and typeof(featured_media) in ('integer', 'null')))
and (((+status = 'draft'
and +status glob +'draft'))
or ((+status = 'pending'
and +status glob +'pending'))
or ((+status = 'publish'
and +status glob +'publish'))
or ((+status = 'trash'
and +status glob +'trash')))
and (`content_entries`.`trashed_status` is null
or ((trashed_status = 'draft'
and trashed_status glob +'draft'))
or ((trashed_status = 'pending'
and trashed_status glob +'pending'))
or ((trashed_status = 'publish'
and trashed_status glob +'publish'))
or ((trashed_status = 'trash'
and trashed_status glob +'trash')))
and (not ((status = 'publish'
and status glob +'publish'))
or `content_entries`.`public_slug` is not null)
and ((typeof(published_at) = 'text'
and (published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', published_at) is substr(published_at, 1, 19)))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((typeof(created_at) = 'text'
and (created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', created_at) is substr(created_at, 1, 19)))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((typeof(updated_at) = 'text'
and (updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', updated_at) is substr(updated_at, 1, 19)))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?) as `known` from `content_entries` where ((type = 'post'
and type glob +'post'))
and ((status = 'trash'
and status glob +'trash'))
and ((typeof(type) = 'text'
and typeof(title) = 'text'
and typeof(slug) = 'text'
and typeof(body) = 'text'
and typeof(excerpt) = 'text'
and typeof(status) = 'text'
and typeof(author_id) = 'integer'
and typeof(menu_order) = 'integer'
and typeof(month) = 'integer'
and menu_order between -2147483648
and 2147483647
and month between -2147483648
and 2147483647
and typeof(public_slug) in ('text', 'null')
and typeof(trashed_status) in ('text', 'null')
and typeof(parent_id) in ('integer', 'null')
and typeof(featured_media) in ('integer', 'null')))
and (((+status = 'draft'
and +status glob +'draft'))
or ((+status = 'pending'
and +status glob +'pending'))
or ((+status = 'publish'
and +status glob +'publish'))
or ((+status = 'trash'
and +status glob +'trash')))
and (`content_entries`.`trashed_status` is null
or ((trashed_status = 'draft'
and trashed_status glob +'draft'))
or ((trashed_status = 'pending'
and trashed_status glob +'pending'))
or ((trashed_status = 'publish'
and trashed_status glob +'publish'))
or ((trashed_status = 'trash'
and trashed_status glob +'trash')))
and (not ((status = 'publish'
and status glob +'publish'))
or `content_entries`.`public_slug` is not null)
and ((typeof(published_at) = 'text'
and (published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', published_at) is substr(published_at, 1, 19)))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((typeof(created_at) = 'text'
and (created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', created_at) is substr(created_at, 1, 19)))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((typeof(updated_at) = 'text'
and (updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', updated_at) is substr(updated_at, 1, 19)))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?
and (`content_entries`.`author_id` = ?
or (((status = 'publish'
and status glob +'publish'))
and `content_entries`.`published_at` <= ?))
and ((typeof(type) = 'text'
and typeof(title) = 'text'
and typeof(slug) = 'text'
and typeof(body) = 'text'
and typeof(excerpt) = 'text'
and typeof(status) = 'text'
and typeof(author_id) = 'integer'
and typeof(menu_order) = 'integer'
and typeof(month) = 'integer'
and menu_order between -2147483648
and 2147483647
and month between -2147483648
and 2147483647
and typeof(public_slug) in ('text', 'null')
and typeof(trashed_status) in ('text', 'null')
and typeof(parent_id) in ('integer', 'null')
and typeof(featured_media) in ('integer', 'null')))
and (((+status = 'draft'
and +status glob +'draft'))
or ((+status = 'pending'
and +status glob +'pending'))
or ((+status = 'publish'
and +status glob +'publish'))
or ((+status = 'trash'
and +status glob +'trash')))
and (`content_entries`.`trashed_status` is null
or ((trashed_status = 'draft'
and trashed_status glob +'draft'))
or ((trashed_status = 'pending'
and trashed_status glob +'pending'))
or ((trashed_status = 'publish'
and trashed_status glob +'publish'))
or ((trashed_status = 'trash'
and trashed_status glob +'trash')))
and (not ((status = 'publish'
and status glob +'publish'))
or `content_entries`.`public_slug` is not null)
and ((typeof(published_at) = 'text'
and (published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or published_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', published_at) is substr(published_at, 1, 19)))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((typeof(created_at) = 'text'
and (created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or created_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', created_at) is substr(created_at, 1, 19)))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((typeof(updated_at) = 'text'
and (updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00'
or updated_at glob '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00')
and strftime('%Y-%m-%dT%H:%M:%S', updated_at) is substr(updated_at, 1, 19)))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ? order by `content_entries`.`published_at` desc, `content_entries`.`id` desc limit 20 offset 0
