{{- define "split-brain.fullname" -}}
{{- if contains "split-brain" .Release.Name -}}
{{- .Release.Name | trunc 50 | trimSuffix "-" -}}
{{- else -}}
{{- printf "split-brain-%s" .Release.Name | trunc 50 | trimSuffix "-" -}}
{{- end -}}
{{- end -}}

{{/* Call with (dict "root" $ "component" "api"). */}}
{{- define "split-brain.selectorLabels" -}}
app.kubernetes.io/name: split-brain-{{ .component }}
app.kubernetes.io/instance: {{ .root.Release.Name }}
{{- end -}}

{{- define "split-brain.labels" -}}
{{ include "split-brain.selectorLabels" . }}
app.kubernetes.io/part-of: split-brain
app.kubernetes.io/version: {{ .root.Chart.AppVersion | quote }}
app.kubernetes.io/managed-by: {{ .root.Release.Service }}
helm.sh/chart: {{ printf "%s-%s" .root.Chart.Name .root.Chart.Version | quote }}
{{- end -}}

{{- define "split-brain.image" -}}
{{ .root.Values.image.registry }}/{{ .root.Values.image.repository }}/{{ .component }}:{{ .root.Values.image.tag | default .root.Chart.AppVersion }}
{{- end -}}

{{/* The component's host: <fullname>-<component><route.hostSuffix>. Call with (dict "root" $ "component" "api"). */}}
{{- define "split-brain.host" -}}
{{ include "split-brain.fullname" .root }}-{{ .component }}{{ required "route.hostSuffix must be set" .root.Values.route.hostSuffix }}
{{- end -}}

{{- define "split-brain.tlsSecret" -}}
{{ (index .root.Values.tls .component).existingSecret | default (printf "%s-%s-tls" (include "split-brain.fullname" .root) .component) }}
{{- end -}}

{{/*
The web app's address as a browser's Origin names it, and the MCP server's
accepted Host, depend on how the cluster exposes the services.
*/}}
{{- define "split-brain.mcpHost" -}}
{{- if .Values.ingress.enabled -}}
{{ .Values.ingress.host }}
{{- else -}}
{{ include "split-brain.host" (dict "root" . "component" "mcp") }}
{{- end -}}
{{- end -}}

{{/* No user ID unless the values give one: OpenShift assigns it. Call with (dict "root" $ "component" "api"). */}}
{{- define "split-brain.podSecurityContext" -}}
runAsNonRoot: true
seccompProfile:
  type: RuntimeDefault
{{- with (index .root.Values.securityContext .component) }}
{{ toYaml . }}
{{- end }}
{{- end -}}

{{- define "split-brain.containerSecurityContext" -}}
allowPrivilegeEscalation: false
readOnlyRootFilesystem: true
capabilities:
  drop: [ALL]
{{- end -}}
