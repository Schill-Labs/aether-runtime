// Place this file in Assets/Editor/AetherExportUnity.cs inside your Unity project.
// Then click: Aether Engine -> Export Project to Aether Studio
// Legally exports the active Unity scene, PBR materials, prefab hierarchies, AnimationClips,
// C# scripts, shaders, textures, reference camera PNG, and OBJ geometry into a canonical
// `.aetherport` bundle (directory + optional zip) for Aether Studio.

#if UNITY_EDITOR
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Reflection;
using System.Text;
using UnityEditor;
using UnityEngine;
using UnityEngine.SceneManagement;

public static class AetherExportUnity
{
    private static readonly string[] DrmSkipExtensions =
    {
        ".unitypackage", ".assetbundle", ".bundle", ".pak", ".ucas", ".utoc", ".uasset", ".umap"
    };

    private sealed class ExportedEntityRecord
    {
        public int Id;
        public string Name;
        public string SourceType;
        public float[] Position;
        public float[] RotationQuatRh;
        public float[] Scale;
        public string MeshRel;
        public int MaterialId;
        public string MaterialPreset;
        public string ColliderShape;
        public float[] ColliderHalfExtents;
        public float ColliderRadius;
        public bool IsTrigger;
        public string PrefabName;
        public List<string> Scripts = new List<string>();
        public bool HasLight;
        public string LightKind;
        public float[] LightColor;
        public float LightIntensity;
        public float LightRadius;
        public bool CastShadows;
        public bool HasCamera;
        public float CameraFov;
        public float CameraNear;
        public float CameraFar;
        public bool IsPrimaryCamera;
    }

    private sealed class ExportedMaterialRecord
    {
        public int Id;
        public string Name;
        public string ShaderName;
        public float[] Albedo;
        public float Metallic;
        public float Roughness;
        public float[] Emission;
        public float AlphaCutoff;
        public bool DoubleSided;
        public Dictionary<string, string> Textures = new Dictionary<string, string>();
    }

    [MenuItem("Aether Engine/Export Project to Aether Studio")]
    public static void ExportActiveProjectToAether()
    {
        string defaultFolderName = SanitizeFileName(Application.productName) + "_AetherExport.aetherport";
        string outDir = EditorUtility.SaveFolderPanel(
            "Select Aether Studio .aetherport Export Folder",
            Path.GetDirectoryName(Application.dataPath),
            defaultFolderName
        );
        if (string.IsNullOrEmpty(outDir))
        {
            return;
        }

        string bundleDir = outDir.EndsWith(".aetherport", StringComparison.OrdinalIgnoreCase)
            ? outDir
            : Path.Combine(outDir, defaultFolderName);

        ExportProjectToBundle(bundleDir, outDir, createZipArchive: true);
    }

    public static string ExportProjectToBundle(string bundleDir, string legacyDir = null, bool createZipArchive = true)
    {
        Directory.CreateDirectory(bundleDir);
        string assetsDir = Path.Combine(bundleDir, "assets");
        string scriptsDir = Path.Combine(bundleDir, "scripts");
        string shadersDir = Path.Combine(bundleDir, "shaders");
        string referenceDir = Path.Combine(bundleDir, "reference");
        string parityDir = Path.Combine(bundleDir, "parity");
        Directory.CreateDirectory(assetsDir);
        Directory.CreateDirectory(scriptsDir);
        Directory.CreateDirectory(shadersDir);
        Directory.CreateDirectory(referenceDir);
        Directory.CreateDirectory(parityDir);

        Scene activeScene = SceneManager.GetActiveScene();
        var rootObjects = activeScene.GetRootGameObjects();

        var actorEntries = new List<string>();
        var lightEntries = new List<string>();
        var entityRecords = new List<ExportedEntityRecord>();
        var materialSet = new Dictionary<int, Material>();
        var materialIdMap = new Dictionary<int, int>();
        var exportedMeshes = new Dictionary<int, string>();
        var assetManifestList = new List<string>();
        var scriptManifestList = new List<string>();
        var shaderManifestList = new List<string>();
        var referenceManifestList = new List<string>();
        var skippedDrmPackages = new List<string>();

        string cameraJson = "null";
        Camera primaryCamObj = null;
        int nextEntityId = 1;
        int nextMaterialId = 1;

        foreach (var root in rootObjects)
        {
            TraverseGameObject(
                root,
                assetsDir,
                actorEntries,
                lightEntries,
                entityRecords,
                materialSet,
                materialIdMap,
                exportedMeshes,
                assetManifestList,
                ref nextEntityId,
                ref nextMaterialId,
                ref cameraJson,
                ref primaryCamObj
            );
        }

        // Export materials and copy non-DRM textures into assets/
        var matEntries = new List<string>();
        var matRecords = new List<ExportedMaterialRecord>();
        foreach (var kv in materialSet)
        {
            int matId = materialIdMap[kv.Key];
            ExportedMaterialRecord rec;
            matEntries.Add(SerializeMaterial(kv.Value, matId, assetsDir, assetManifestList, skippedDrmPackages, out rec));
            matRecords.Add(rec);
        }

        // Copy project scripts (.cs), shaders (.shader/.hlsl/.cginc), and audio assets safely (skipping DRM packages)
        var usedAssetRels = new HashSet<string>(assetManifestList, StringComparer.OrdinalIgnoreCase);
        var usedScriptRels = new HashSet<string>(scriptManifestList, StringComparer.OrdinalIgnoreCase);
        var usedShaderRels = new HashSet<string>(shaderManifestList, StringComparer.OrdinalIgnoreCase);
        CopyProjectScriptsShadersAndAudio(
            assetsDir,
            scriptsDir,
            shadersDir,
            assetManifestList,
            scriptManifestList,
            shaderManifestList,
            usedAssetRels,
            usedScriptRels,
            usedShaderRels,
            skippedDrmPackages
        );

        // Export AnimationClips
        var animEntries = ExportProjectAnimationClips();

        // Capture reference camera JSON + PNG if an active camera exists
        Camera refCam = primaryCamObj != null ? primaryCamObj : Camera.main;
        CaptureCameraReference(refCam, referenceDir, referenceManifestList);

        // Emit backwards-compatible `aether_unity_export.json`
        var sb = new StringBuilder();
        sb.AppendLine("{");
        sb.AppendLine("  \"engine\": \"unity\",");
        sb.AppendLine("  \"coordinate_space\": \"unity_lh\",");
        sb.AppendLine("  \"project_name\": \"" + EscapeJson(Application.productName) + "\",");
        sb.AppendLine("  \"scene_name\": \"" + EscapeJson(activeScene.name) + "\",");
        sb.AppendLine("  \"camera\": " + cameraJson + ",");
        sb.AppendLine("  \"actors\": [\n" + string.Join(",\n", actorEntries) + "\n  ],");
        sb.AppendLine("  \"lights\": [\n" + string.Join(",\n", lightEntries) + "\n  ],");
        sb.AppendLine("  \"materials\": [\n" + string.Join(",\n", matEntries) + "\n  ],");
        sb.AppendLine("  \"animations\": [\n" + string.Join(",\n", animEntries) + "\n  ]");
        sb.AppendLine("}");

        string companionJsonText = sb.ToString();
        string bundleCompanionFile = Path.Combine(bundleDir, "aether_unity_export.json");
        File.WriteAllText(bundleCompanionFile, companionJsonText, Encoding.UTF8);

        if (!string.IsNullOrEmpty(legacyDir) && !string.Equals(Path.GetFullPath(legacyDir), Path.GetFullPath(bundleDir), StringComparison.OrdinalIgnoreCase))
        {
            string legacyExportFile = Path.Combine(legacyDir, "aether_unity_export.json");
            File.WriteAllText(legacyExportFile, companionJsonText, Encoding.UTF8);
        }

        // Emit canonical `scene.aether` (`aether_scene v1`)
        string aetherSceneText = BuildAetherSceneV1(
            string.IsNullOrEmpty(activeScene.name) ? Application.productName : activeScene.name,
            entityRecords,
            matRecords,
            nextEntityId,
            nextMaterialId
        );
        File.WriteAllText(Path.Combine(bundleDir, "scene.aether"), aetherSceneText, Encoding.UTF8);

        // Emit `manifest.json` (`aetherport.v1`)
        string manifestJson = BuildManifestJson(
            Application.productName,
            assetManifestList,
            scriptManifestList,
            shaderManifestList,
            referenceManifestList,
            skippedDrmPackages
        );
        File.WriteAllText(Path.Combine(bundleDir, "manifest.json"), manifestJson, Encoding.UTF8);

        // Optional `.aetherport` zip archive via System.IO.Compression.ZipFile (when available)
        if (createZipArchive)
        {
            TryCreateZipArchive(bundleDir, bundleDir + ".zip");
        }

        Debug.Log("[Aether Studio] .aetherport export complete: " + bundleDir +
                  " (" + actorEntries.Count + " actors, " + lightEntries.Count + " lights, " +
                  matEntries.Count + " materials, " + exportedMeshes.Count + " meshes, " +
                  animEntries.Count + " animations, " + scriptManifestList.Count + " scripts)");
        EditorUtility.RevealInFinder(bundleCompanionFile);
        return bundleDir;
    }

    private static void TraverseGameObject(
        GameObject go,
        string assetsDir,
        List<string> actorEntries,
        List<string> lightEntries,
        List<ExportedEntityRecord> entityRecords,
        Dictionary<int, Material> materialSet,
        Dictionary<int, int> materialIdMap,
        Dictionary<int, string> exportedMeshes,
        List<string> assetManifestList,
        ref int nextEntityId,
        ref int nextMaterialId,
        ref string cameraJson,
        ref Camera primaryCamObj)
    {
        if (!go.activeInHierarchy)
        {
            return;
        }

        Transform tr = go.transform;
        Vector3 pos = tr.position;
        Vector3 scale = tr.lossyScale;
        Quaternion q = tr.rotation;
        // Unity LH (+Z fwd) -> Aether RH (-Z fwd): position [x, y, -z], quat [-x, -y, z, w]
        float[] posRh = { pos.x, pos.y, -pos.z };
        float[] quatRh = { -q.x, -q.y, q.z, q.w };
        float[] scaleArr = { scale.x, scale.y, scale.z };
        float yawRad = -tr.eulerAngles.y * Mathf.Deg2Rad;

        var cam = go.GetComponent<Camera>();
        if (cam != null && cameraJson == "null")
        {
            primaryCamObj = cam;
            Vector3 tgt = pos + tr.forward * 6.0f;
            cameraJson = string.Format(
                CultureInfo.InvariantCulture,
                "{{\"eye\":[{0:F4},{1:F4},{2:F4}],\"target\":[{3:F4},{4:F4},{5:F4}],\"fovy_deg\":{6:F2}}}",
                pos.x, pos.y, pos.z, tgt.x, tgt.y, tgt.z, cam.fieldOfView
            );
        }

        var light = go.GetComponent<Light>();
        if (light != null)
        {
            string kind = light.type == LightType.Directional ? "directional"
                : (light.type == LightType.Spot ? "spot" : "point");
            lightEntries.Add(string.Format(
                CultureInfo.InvariantCulture,
                "    {{\"name\":\"{0}\",\"kind\":\"{1}\",\"position\":[{2:F4},{3:F4},{4:F4}],\"color\":[{5:F4},{6:F4},{7:F4}],\"intensity\":{8:F3},\"radius\":{9:F3},\"cast_shadows\":{10}}}",
                EscapeJson(go.name), kind, pos.x, pos.y, pos.z,
                light.color.r, light.color.g, light.color.b,
                light.intensity * 6.0f, Mathf.Max(light.range, 1.0f),
                light.shadows != LightShadows.None ? "true" : "false"
            ));
        }

        string meshRel = "";
        var mf = go.GetComponent<MeshFilter>();
        if (mf != null && mf.sharedMesh != null)
        {
            Mesh mesh = mf.sharedMesh;
            int id = mesh.GetInstanceID();
            if (!exportedMeshes.TryGetValue(id, out meshRel))
            {
                string safeName = SanitizeFileName(mesh.name) + "_" + Math.Abs(id) + ".obj";
                string objPath = Path.Combine(assetsDir, safeName);
                WriteMeshToObj(mesh, objPath);
                meshRel = "assets/" + safeName;
                exportedMeshes[id] = meshRel;
                AddUnique(assetManifestList, meshRel);
            }
        }

        int primaryMatId = 0;
        var renderer = go.GetComponent<Renderer>();
        if (renderer != null && renderer.sharedMaterials != null)
        {
            foreach (var mat in renderer.sharedMaterials)
            {
                if (mat != null)
                {
                    int key = mat.GetInstanceID();
                    materialSet[key] = mat;
                    if (!materialIdMap.ContainsKey(key))
                    {
                        materialIdMap[key] = nextMaterialId++;
                    }
                    if (primaryMatId == 0)
                    {
                        primaryMatId = materialIdMap[key];
                    }
                }
            }
        }

        var scriptJsonNames = new List<string>();
        var scriptPlainNames = new List<string>();
        foreach (var mb in go.GetComponents<MonoBehaviour>())
        {
            if (mb != null)
            {
                string sname = mb.GetType().Name;
                scriptJsonNames.Add("\"" + EscapeJson(sname) + "\"");
                scriptPlainNames.Add(sname);
            }
        }

        // Inspect colliders & prefab status
        string colliderShape = null;
        float[] colliderHalfExtents = { 0.5f, 0.5f, 0.5f };
        float colliderRadius = 0.5f;
        bool isTrigger = false;
        var boxCol = go.GetComponent<BoxCollider>();
        var sphereCol = go.GetComponent<SphereCollider>();
        var capCol = go.GetComponent<CapsuleCollider>();
        if (boxCol != null)
        {
            colliderShape = "box";
            colliderHalfExtents = new[] { boxCol.size.x * 0.5f, boxCol.size.y * 0.5f, boxCol.size.z * 0.5f };
            isTrigger = boxCol.isTrigger;
        }
        else if (sphereCol != null)
        {
            colliderShape = "sphere";
            colliderRadius = sphereCol.radius;
            isTrigger = sphereCol.isTrigger;
        }
        else if (capCol != null)
        {
            colliderShape = "capsule";
            colliderRadius = capCol.radius;
            colliderHalfExtents = new[] { capCol.radius, capCol.height * 0.5f, capCol.radius };
            isTrigger = capCol.isTrigger;
        }

        string prefabName = PrefabUtility.IsPartOfAnyPrefab(go)
            ? PrefabUtility.GetPrefabAssetPathOfNearestInstanceRoot(go)
            : null;

        var rec = new ExportedEntityRecord
        {
            Id = nextEntityId++,
            Name = go.name,
            SourceType = "Unity.GameObject",
            Position = posRh,
            RotationQuatRh = quatRh,
            Scale = scaleArr,
            MeshRel = meshRel,
            MaterialId = primaryMatId,
            MaterialPreset = "metal_dark",
            ColliderShape = colliderShape,
            ColliderHalfExtents = colliderHalfExtents,
            ColliderRadius = colliderRadius,
            IsTrigger = isTrigger,
            PrefabName = prefabName,
            Scripts = scriptPlainNames,
            HasLight = light != null,
            LightKind = light != null ? (light.type == LightType.Directional ? "directional" : (light.type == LightType.Spot ? "spot" : "point")) : "point",
            LightColor = light != null ? new[] { light.color.r, light.color.g, light.color.b } : new[] { 1f, 1f, 1f },
            LightIntensity = light != null ? light.intensity * 6.0f : 1.0f,
            LightRadius = light != null ? Mathf.Max(light.range, 1.0f) : 10.0f,
            CastShadows = light != null && light.shadows != LightShadows.None,
            HasCamera = cam != null,
            CameraFov = cam != null ? cam.fieldOfView : 55.0f,
            CameraNear = cam != null ? cam.nearClipPlane : 0.1f,
            CameraFar = cam != null ? cam.farClipPlane : 400.0f,
            IsPrimaryCamera = cam != null && cam == primaryCamObj
        };
        entityRecords.Add(rec);

        if (cam == null && light == null)
        {
            actorEntries.Add(string.Format(
                CultureInfo.InvariantCulture,
                "    {{\"name\":\"{0}\",\"source_type\":\"Unity.GameObject\",\"position\":[{1:F4},{2:F4},{3:F4}],\"yaw\":{4:F4},\"scale\":[{5:F4},{6:F4},{7:F4}],\"mesh_hint\":{8},\"scripts\":[{9}]}}",
                EscapeJson(go.name), pos.x, pos.y, pos.z, yawRad,
                scale.x, scale.y, scale.z,
                string.IsNullOrEmpty(meshRel) ? "null" : "\"" + EscapeJson(meshRel) + "\"",
                string.Join(",", scriptJsonNames)
            ));
        }

        for (int i = 0; i < tr.childCount; i++)
        {
            TraverseGameObject(
                tr.GetChild(i).gameObject,
                assetsDir,
                actorEntries,
                lightEntries,
                entityRecords,
                materialSet,
                materialIdMap,
                exportedMeshes,
                assetManifestList,
                ref nextEntityId,
                ref nextMaterialId,
                ref cameraJson,
                ref primaryCamObj
            );
        }
    }

    private static string SerializeMaterial(
        Material mat,
        int matId,
        string assetsDir,
        List<string> assetManifestList,
        List<string> skippedDrmPackages,
        out ExportedMaterialRecord rec)
    {
        Color albedo = mat.HasProperty("_BaseColor") ? mat.GetColor("_BaseColor")
            : (mat.HasProperty("_Color") ? mat.GetColor("_Color") : Color.white);
        float metallic = mat.HasProperty("_Metallic") ? mat.GetFloat("_Metallic") : 0.0f;
        float smoothness = mat.HasProperty("_Smoothness") ? mat.GetFloat("_Smoothness")
            : (mat.HasProperty("_Glossiness") ? mat.GetFloat("_Glossiness") : 0.5f);
        float roughness = Mathf.Clamp(1.0f - smoothness, 0.04f, 1.0f);
        Color emission = mat.HasProperty("_EmissionColor") ? mat.GetColor("_EmissionColor") : Color.black;
        float cutoff = mat.HasProperty("_Cutoff") ? mat.GetFloat("_Cutoff") : 0.5f;
        bool doubleSided = mat.HasProperty("_Cull") && mat.GetFloat("_Cull") <= 0.5f;

        var texPairs = new List<string>();
        var texDict = new Dictionary<string, string>();
        string projectRoot = Path.GetDirectoryName(Application.dataPath);
        foreach (string slot in new[] { "_BaseMap", "_MainTex", "_BumpMap", "_MetallicGlossMap", "_EmissionMap" })
        {
            if (mat.HasProperty(slot))
            {
                Texture tex = mat.GetTexture(slot);
                if (tex != null)
                {
                    string assetPath = AssetDatabase.GetAssetPath(tex);
                    if (!string.IsNullOrEmpty(assetPath))
                    {
                        if (IsDrmSkippedPath(assetPath))
                        {
                            AddUnique(skippedDrmPackages, assetPath);
                            continue;
                        }
                        string copiedRel = CopyAssetFileInto(projectRoot, assetPath, assetsDir, "tex_");
                        string finalRef = string.IsNullOrEmpty(copiedRel) ? assetPath : copiedRel;
                        if (!string.IsNullOrEmpty(copiedRel))
                        {
                            AddUnique(assetManifestList, copiedRel);
                        }
                        texDict[slot] = finalRef;
                        texPairs.Add("\"" + slot + "\":\"" + EscapeJson(finalRef) + "\"");
                    }
                }
            }
        }

        string shaderName = mat.shader != null ? mat.shader.name : "Standard";
        rec = new ExportedMaterialRecord
        {
            Id = matId,
            Name = mat.name,
            ShaderName = shaderName,
            Albedo = new[] { albedo.r, albedo.g, albedo.b },
            Metallic = metallic,
            Roughness = roughness,
            Emission = new[] { emission.r, emission.g, emission.b },
            AlphaCutoff = cutoff,
            DoubleSided = doubleSided,
            Textures = texDict
        };

        return string.Format(
            CultureInfo.InvariantCulture,
            "    {{\"name\":\"{0}\",\"shader\":\"{1}\",\"albedo\":[{2:F4},{3:F4},{4:F4}],\"metallic\":{5:F4},\"roughness\":{6:F4},\"emission\":[{7:F4},{8:F4},{9:F4}],\"alpha_cutoff\":{10:F4},\"double_sided\":{11},\"textures\":{{{12}}}}}",
            EscapeJson(mat.name), EscapeJson(shaderName),
            albedo.r, albedo.g, albedo.b, metallic, roughness,
            emission.r, emission.g, emission.b, cutoff,
            doubleSided ? "true" : "false", string.Join(",", texPairs)
        );
    }

    private static void CopyProjectScriptsShadersAndAudio(
        string assetsDir,
        string scriptsDir,
        string shadersDir,
        List<string> assetManifestList,
        List<string> scriptManifestList,
        List<string> shaderManifestList,
        HashSet<string> usedAssetRels,
        HashSet<string> usedScriptRels,
        HashSet<string> usedShaderRels,
        List<string> skippedDrmPackages)
    {
        string projectRoot = Path.GetDirectoryName(Application.dataPath);
        if (!Directory.Exists(Application.dataPath))
        {
            return;
        }
        foreach (string file in Directory.GetFiles(Application.dataPath, "*.*", SearchOption.AllDirectories))
        {
            string ext = Path.GetExtension(file).ToLowerInvariant();
            if (IsDrmSkippedPath(file))
            {
                AddUnique(skippedDrmPackages, file);
                continue;
            }
            string relFromProject = file.StartsWith(projectRoot, StringComparison.OrdinalIgnoreCase)
                ? file.Substring(projectRoot.Length).TrimStart(Path.DirectorySeparatorChar, Path.AltDirectorySeparatorChar)
                : Path.GetFileName(file);
            string safeRel = relFromProject.Replace('\\', '/');
            string relInsideAssets = safeRel.StartsWith("Assets/", StringComparison.OrdinalIgnoreCase)
                ? safeRel.Substring("Assets/".Length)
                : safeRel;
            string sanitizedSub = SanitizeRelativeSubpath(relInsideAssets);

            if (ext == ".cs")
            {
                if (safeRel.IndexOf("AetherExportUnity.cs", StringComparison.OrdinalIgnoreCase) >= 0)
                {
                    continue;
                }
                string uniqueSub = AllocateUniqueSubpath(scriptsDir, "scripts", sanitizedSub, usedScriptRels);
                string dst = Path.Combine(scriptsDir, uniqueSub.Replace('/', Path.DirectorySeparatorChar));
                Directory.CreateDirectory(Path.GetDirectoryName(dst));
                File.Copy(file, dst, true);
                AddUnique(scriptManifestList, "scripts/" + uniqueSub);
            }
            else if (ext == ".shader" || ext == ".hlsl" || ext == ".cginc" || ext == ".compute")
            {
                string uniqueSub = AllocateUniqueSubpath(shadersDir, "shaders", sanitizedSub, usedShaderRels);
                string dst = Path.Combine(shadersDir, uniqueSub.Replace('/', Path.DirectorySeparatorChar));
                Directory.CreateDirectory(Path.GetDirectoryName(dst));
                File.Copy(file, dst, true);
                string shaderRel = "shaders/" + uniqueSub;
                AddUnique(shaderManifestList, shaderRel);
                AddUnique(scriptManifestList, shaderRel);
            }
            else if (ext == ".png" || ext == ".jpg" || ext == ".jpeg" || ext == ".tga" || ext == ".hdr" || ext == ".wav" || ext == ".ogg")
            {
                string uniqueSub = AllocateUniqueSubpath(assetsDir, "assets", sanitizedSub, usedAssetRels);
                string dst = Path.Combine(assetsDir, uniqueSub.Replace('/', Path.DirectorySeparatorChar));
                Directory.CreateDirectory(Path.GetDirectoryName(dst));
                if (!File.Exists(dst))
                {
                    File.Copy(file, dst, true);
                }
                AddUnique(assetManifestList, "assets/" + uniqueSub);
            }
        }
    }

    private static string CopyAssetFileInto(string projectRoot, string assetRelPath, string destDir, string prefix)
    {
        try
        {
            string full = Path.Combine(projectRoot, assetRelPath);
            if (!File.Exists(full))
            {
                return null;
            }
            string relNorm = assetRelPath.Replace('\\', '/');
            if (relNorm.StartsWith("Assets/", StringComparison.OrdinalIgnoreCase))
            {
                relNorm = relNorm.Substring("Assets/".Length);
            }
            string sanitizedSub = SanitizeRelativeSubpath(relNorm);
            int lastSlash = sanitizedSub.LastIndexOf('/');
            string prefixedSub = lastSlash >= 0
                ? sanitizedSub.Substring(0, lastSlash + 1) + prefix + sanitizedSub.Substring(lastSlash + 1)
                : prefix + sanitizedSub;
            string dst = Path.Combine(destDir, prefixedSub.Replace('/', Path.DirectorySeparatorChar));
            Directory.CreateDirectory(Path.GetDirectoryName(dst));
            File.Copy(full, dst, true);
            return "assets/" + prefixedSub;
        }
        catch
        {
            return null;
        }
    }

    private static void CaptureCameraReference(Camera cam, string referenceDir, List<string> referenceManifestList)
    {
        if (cam == null)
        {
            return;
        }
        Transform tr = cam.transform;
        Vector3 p = tr.position;
        Vector3 tgt = p + tr.forward * 6.0f;
        string camJson = string.Format(
            CultureInfo.InvariantCulture,
            "{{\n  \"eye\": [{0:F4}, {1:F4}, {2:F4}],\n  \"target\": [{3:F4}, {4:F4}, {5:F4}],\n  \"up\": [0.0, 1.0, 0.0],\n  \"fovy_deg\": {6:F2},\n  \"znear\": {7:F4},\n  \"zfar\": {8:F2}\n}}\n",
            p.x, p.y, -p.z, tgt.x, tgt.y, -tgt.z, cam.fieldOfView, cam.nearClipPlane, cam.farClipPlane
        );
        string camPath = Path.Combine(referenceDir, "camera.json");
        File.WriteAllText(camPath, camJson, Encoding.UTF8);
        AddUnique(referenceManifestList, "reference/camera.json");

        try
        {
            int w = 512;
            int h = 288;
            var rt = new RenderTexture(w, h, 24, RenderTextureFormat.ARGB32);
            var prevTarget = cam.targetTexture;
            var prevActive = RenderTexture.active;
            cam.targetTexture = rt;
            cam.Render();
            RenderTexture.active = rt;
            var tex = new Texture2D(w, h, TextureFormat.RGBA32, false);
            tex.ReadPixels(new Rect(0, 0, w, h), 0, 0);
            tex.Apply();
            byte[] png = tex.EncodeToPNG();
            string refPng = Path.Combine(referenceDir, "reference.png");
            File.WriteAllBytes(refPng, png);
            AddUnique(referenceManifestList, "reference/reference.png");

            cam.targetTexture = prevTarget;
            RenderTexture.active = prevActive;
            UnityEngine.Object.DestroyImmediate(rt);
            UnityEngine.Object.DestroyImmediate(tex);
        }
        catch (Exception ex)
        {
            Debug.LogWarning("[Aether Studio] Reference PNG capture skipped: " + ex.Message);
        }
    }

    private static string BuildAetherSceneV1(
        string sceneName,
        List<ExportedEntityRecord> entities,
        List<ExportedMaterialRecord> materials,
        int nextEntityId,
        int nextMaterialId)
    {
        int activeCamId = 0;
        foreach (var e in entities)
        {
            if (e.HasCamera && (e.IsPrimaryCamera || activeCamId == 0))
            {
                activeCamId = e.Id;
            }
        }
        var sb = new StringBuilder();
        sb.AppendFormat(
            CultureInfo.InvariantCulture,
            "aether_scene v1 \"{0}\" next_entity_id={1} next_material_id={2} active_camera={3}\n",
            EscapeAetherStr(sceneName),
            Math.Max(1, nextEntityId),
            Math.Max(1, nextMaterialId),
            activeCamId > 0 ? activeCamId.ToString(CultureInfo.InvariantCulture) : "none"
        );
        sb.AppendLine("weather {");
        sb.AppendLine("  preset = \"clear\"");
        sb.AppendLine("  time_of_day_hour = 14");
        sb.AppendLine("}");

        foreach (var m in materials)
        {
            sb.AppendFormat(CultureInfo.InvariantCulture, "material {0} \"{1}\" {{\n", m.Id, EscapeAetherStr(m.Name));
            sb.AppendLine("  preset = \"custom\"");
            sb.AppendFormat(CultureInfo.InvariantCulture, "  shader_model = {0}\n", ToAetherShaderModel(m.ShaderName));
            sb.AppendFormat(CultureInfo.InvariantCulture, "  base_color = [{0:F4}, {1:F4}, {2:F4}, 1]\n", m.Albedo[0], m.Albedo[1], m.Albedo[2]);
            sb.AppendFormat(CultureInfo.InvariantCulture, "  metallic = {0:F4}\n", m.Metallic);
            sb.AppendFormat(CultureInfo.InvariantCulture, "  roughness = {0:F4}\n", m.Roughness);
            sb.AppendFormat(CultureInfo.InvariantCulture, "  emissive = [{0:F4}, {1:F4}, {2:F4}]\n", m.Emission[0], m.Emission[1], m.Emission[2]);
            sb.AppendFormat(CultureInfo.InvariantCulture, "  alpha_cutoff = {0:F4}\n", m.AlphaCutoff);
            sb.AppendFormat(CultureInfo.InvariantCulture, "  double_sided = {0}\n", m.DoubleSided ? "true" : "false");
            foreach (var kv in m.Textures)
            {
                sb.AppendFormat(CultureInfo.InvariantCulture, "  texture \"{0}\" = \"{1}\"\n", EscapeAetherStr(kv.Key), EscapeAetherStr(kv.Value));
            }
            sb.AppendLine("}");
        }

        foreach (var e in entities)
        {
            sb.AppendFormat(CultureInfo.InvariantCulture, "entity {0} \"{1}\" {{\n", e.Id, EscapeAetherStr(e.Name));
            sb.AppendLine("  parent = none");
            sb.AppendLine("  visible = true");
            sb.AppendFormat(CultureInfo.InvariantCulture, "  t = [{0:F4}, {1:F4}, {2:F4}]\n", e.Position[0], e.Position[1], e.Position[2]);
            sb.AppendFormat(CultureInfo.InvariantCulture, "  r = [{0:F4}, {1:F4}, {2:F4}, {3:F4}]\n", e.RotationQuatRh[0], e.RotationQuatRh[1], e.RotationQuatRh[2], e.RotationQuatRh[3]);
            sb.AppendFormat(CultureInfo.InvariantCulture, "  s = [{0:F4}, {1:F4}, {2:F4}]\n", e.Scale[0], e.Scale[1], e.Scale[2]);
            if (e.MaterialId > 0)
            {
                sb.AppendFormat(CultureInfo.InvariantCulture, "  material = {0}\n", e.MaterialId);
            }
            if (!string.IsNullOrEmpty(e.MeshRel))
            {
                sb.AppendLine("  mesh {");
                sb.AppendFormat(CultureInfo.InvariantCulture, "    asset_path = \"{0}\"\n", EscapeAetherStr(e.MeshRel));
                sb.AppendLine("  }");
            }
            if (e.HasLight)
            {
                sb.AppendLine("  light {");
                sb.AppendFormat(CultureInfo.InvariantCulture, "    kind = {0}\n", ToAetherLightKind(e.LightKind));
                sb.AppendFormat(CultureInfo.InvariantCulture, "    color = [{0:F4}, {1:F4}, {2:F4}]\n", e.LightColor[0], e.LightColor[1], e.LightColor[2]);
                sb.AppendFormat(CultureInfo.InvariantCulture, "    intensity = {0:F4}\n", e.LightIntensity);
                sb.AppendFormat(CultureInfo.InvariantCulture, "    radius = {0:F4}\n", e.LightRadius);
                sb.AppendFormat(CultureInfo.InvariantCulture, "    cast_shadows = {0}\n", e.CastShadows ? "true" : "false");
                sb.AppendLine("  }");
            }
            if (e.HasCamera)
            {
                sb.AppendLine("  camera {");
                sb.AppendFormat(CultureInfo.InvariantCulture, "    fov_deg = {0:F2}\n", e.CameraFov);
                sb.AppendFormat(CultureInfo.InvariantCulture, "    znear = {0:F4}\n", e.CameraNear);
                sb.AppendFormat(CultureInfo.InvariantCulture, "    zfar = {0:F2}\n", e.CameraFar);
                sb.AppendFormat(CultureInfo.InvariantCulture, "    is_primary = {0}\n", e.IsPrimaryCamera ? "true" : "false");
                sb.AppendLine("  }");
            }
            if (!string.IsNullOrEmpty(e.ColliderShape))
            {
                sb.AppendLine("  physics {");
                sb.AppendLine("    body_type = \"static\"");
                sb.AppendFormat(CultureInfo.InvariantCulture, "    collider_shape = \"{0}\"\n", EscapeAetherStr(e.ColliderShape));
                sb.AppendFormat(CultureInfo.InvariantCulture, "    half_extents = [{0:F4}, {1:F4}, {2:F4}]\n", e.ColliderHalfExtents[0], e.ColliderHalfExtents[1], e.ColliderHalfExtents[2]);
                sb.AppendFormat(CultureInfo.InvariantCulture, "    radius = {0:F4}\n", e.ColliderRadius);
                sb.AppendFormat(CultureInfo.InvariantCulture, "    is_trigger = {0}\n", e.IsTrigger ? "true" : "false");
                sb.AppendLine("  }");
            }
            if (e.Scripts.Count > 0)
            {
                sb.AppendLine("  script {");
                sb.AppendFormat(CultureInfo.InvariantCulture, "    script_id = \"{0}\"\n", EscapeAetherStr(e.Scripts[0]));
                sb.AppendLine("    enabled = true");
                sb.AppendLine("  }");
            }
            sb.AppendLine("}");
        }
        return sb.ToString();
    }

    private static string BuildManifestJson(
        string projectName,
        List<string> assets,
        List<string> scripts,
        List<string> shaders,
        List<string> reference,
        List<string> skippedDrm)
    {
        var sb = new StringBuilder();
        sb.AppendLine("{");
        sb.AppendLine("  \"format\": \"aetherport.v1\",");
        sb.AppendLine("  \"source_engine\": \"unity\",");
        sb.AppendLine("  \"coordinate_space\": \"unity_lh\",");
        sb.AppendLine("  \"scale_to_meters\": 1.0,");
        sb.AppendLine("  \"project_name\": \"" + EscapeJson(projectName) + "\",");
        sb.AppendLine("  \"scene\": \"scene.aether\",");
        sb.AppendLine("  \"companion_json\": \"aether_unity_export.json\",");
        sb.AppendLine("  \"assets\": " + FormatStringArray(assets) + ",");
        sb.AppendLine("  \"scripts\": " + FormatStringArray(scripts) + ",");
        sb.AppendLine("  \"shaders\": " + FormatStringArray(shaders) + ",");
        sb.AppendLine("  \"reference\": " + FormatStringArray(reference) + ",");
        sb.AppendLine("  \"skipped_drm_packages\": " + FormatStringArray(skippedDrm) + ",");
        sb.AppendLine("  \"parity_report\": \"parity/parity_report.json\"");
        sb.AppendLine("}");
        return sb.ToString();
    }

    private static string FormatStringArray(List<string> items)
    {
        if (items == null || items.Count == 0)
        {
            return "[]";
        }
        var quoted = new List<string>(items.Count);
        foreach (string item in items)
        {
            quoted.Add("\"" + EscapeJson(item) + "\"");
        }
        return "[" + string.Join(", ", quoted) + "]";
    }

    private static void TryCreateZipArchive(string sourceDir, string zipPath)
    {
        try
        {
            if (File.Exists(zipPath))
            {
                File.Delete(zipPath);
            }
            Type zipType = Type.GetType("System.IO.Compression.ZipFile, System.IO.Compression.FileSystem")
                ?? Type.GetType("System.IO.Compression.ZipFile, System.IO.Compression.ZipFile");
            if (zipType != null)
            {
                MethodInfo createMethod = zipType.GetMethod("CreateFromDirectory", new[] { typeof(string), typeof(string) });
                if (createMethod != null)
                {
                    createMethod.Invoke(null, new object[] { sourceDir, zipPath });
                }
            }
        }
        catch (Exception ex)
        {
            Debug.LogWarning("[Aether Studio] Optional .aetherport zip archive skipped: " + ex.Message);
        }
    }

    private static bool IsDrmSkippedPath(string path)
    {
        string lower = path.ToLowerInvariant();
        foreach (string ext in DrmSkipExtensions)
        {
            if (lower.EndsWith(ext, StringComparison.Ordinal))
            {
                return true;
            }
        }
        return false;
    }

    private static void AddUnique(List<string> list, string item)
    {
        if (!string.IsNullOrEmpty(item) && !list.Contains(item))
        {
            list.Add(item);
        }
    }

    private static List<string> ExportProjectAnimationClips()
    {
        var results = new List<string>();
        string[] guids = AssetDatabase.FindAssets("t:AnimationClip");
        foreach (string guid in guids)
        {
            string path = AssetDatabase.GUIDToAssetPath(guid);
            var clip = AssetDatabase.LoadAssetAtPath<AnimationClip>(path);
            if (clip == null) continue;

            var bindings = AnimationUtility.GetCurveBindings(clip);
            var kfs = new List<string>();
            foreach (var b in bindings)
            {
                if (!b.propertyName.StartsWith("m_LocalPosition") &&
                    !b.propertyName.StartsWith("localEulerAnglesRaw"))
                {
                    continue;
                }
                var curve = AnimationUtility.GetEditorCurve(clip, b);
                if (curve == null) continue;
                foreach (var key in curve.keys)
                {
                    kfs.Add(string.Format(
                        CultureInfo.InvariantCulture,
                        "{{\"time\":{0:F4},\"bone_path\":\"{1}\",\"property\":\"{2}\",\"value\":[{3:F4},0,0]}}",
                        key.time, EscapeJson(string.IsNullOrEmpty(b.path) ? "Root" : b.path),
                        EscapeJson(b.propertyName), key.value
                    ));
                }
            }
            results.Add(string.Format(
                CultureInfo.InvariantCulture,
                "    {{\"name\":\"{0}\",\"duration_s\":{1:F4},\"keyframes\":[{2}]}}",
                EscapeJson(clip.name), clip.length, string.Join(",", kfs)
            ));
        }
        return results;
    }

    private static void WriteMeshToObj(Mesh mesh, string path)
    {
        var sb = new StringBuilder();
        sb.AppendLine("# Exported legally by AetherExportUnity.cs");
        sb.AppendLine("o " + SanitizeFileName(mesh.name));
        foreach (Vector3 v in mesh.vertices)
        {
            sb.AppendFormat(CultureInfo.InvariantCulture, "v {0:F5} {1:F5} {2:F5}\n", v.x, v.y, -v.z);
        }
        foreach (Vector3 n in mesh.normals)
        {
            sb.AppendFormat(CultureInfo.InvariantCulture, "vn {0:F5} {1:F5} {2:F5}\n", n.x, n.y, -n.z);
        }
        foreach (Vector2 uv in mesh.uv)
        {
            sb.AppendFormat(CultureInfo.InvariantCulture, "vt {0:F5} {1:F5}\n", uv.x, uv.y);
        }
        for (int sub = 0; sub < mesh.subMeshCount; sub++)
        {
            int[] tris = mesh.GetTriangles(sub);
            for (int i = 0; i + 2 < tris.Length; i += 3)
            {
                // Reverse winding for LH -> RH Z negation.
                int a = tris[i] + 1;
                int b = tris[i + 2] + 1;
                int c = tris[i + 1] + 1;
                sb.AppendFormat(CultureInfo.InvariantCulture, "f {0}/{0}/{0} {1}/{1}/{1} {2}/{2}/{2}\n", a, b, c);
            }
        }
        File.WriteAllText(path, sb.ToString(), Encoding.UTF8);
    }

    private static string SanitizeFileName(string name)
    {
        foreach (char c in Path.GetInvalidFileNameChars())
        {
            name = name.Replace(c, '_');
        }
        return string.IsNullOrEmpty(name) ? "Mesh" : name.Replace(' ', '_');
    }

    private static string SanitizeRelativeSubpath(string rel)
    {
        if (string.IsNullOrEmpty(rel))
        {
            return "Asset";
        }
        string[] rawParts = rel.Replace('\\', '/').Split(new[] { '/' }, StringSplitOptions.RemoveEmptyEntries);
        var parts = new List<string>(rawParts.Length);
        foreach (string seg in rawParts)
        {
            if (seg == "." || seg == "..")
            {
                continue;
            }
            parts.Add(SanitizeFileName(seg));
        }
        return parts.Count > 0 ? string.Join("/", parts.ToArray()) : "Asset";
    }

    private static string AllocateUniqueSubpath(string baseDir, string relPrefix, string safeSub, HashSet<string> used)
    {
        string rel = relPrefix + "/" + safeSub;
        if (!used.Contains(rel) && !File.Exists(Path.Combine(baseDir, safeSub.Replace('/', Path.DirectorySeparatorChar))))
        {
            used.Add(rel);
            return safeSub;
        }
        string dir = Path.GetDirectoryName(safeSub);
        string stem = Path.GetFileNameWithoutExtension(safeSub);
        string ext = Path.GetExtension(safeSub);
        int idx = 2;
        while (true)
        {
            string file = stem + "_" + idx + ext;
            string cand = string.IsNullOrEmpty(dir) ? file : dir.Replace('\\', '/') + "/" + file;
            string candRel = relPrefix + "/" + cand;
            if (!used.Contains(candRel) && !File.Exists(Path.Combine(baseDir, cand.Replace('/', Path.DirectorySeparatorChar))))
            {
                used.Add(candRel);
                return cand;
            }
            idx++;
        }
    }

    private static string ToAetherShaderModel(string shaderName)
    {
        string lower = (shaderName ?? "").ToLowerInvariant();
        if (lower.Contains("subsurface") && lower.Contains("skin")) return "SubsurfaceSkin";
        if (lower.Contains("foliage") || lower.Contains("subsurface")) return "SubsurfaceFoliage";
        if (lower.Contains("marschner") || lower.Contains("hair")) return "MarschnerHair";
        if (lower.Contains("cloth") || lower.Contains("sheen")) return "ClothSheen";
        if (lower.Contains("clearcoat") || lower.Contains("clear_coat")) return "Clearcoat";
        if (lower.Contains("water") || lower.Contains("caustic")) return "Water";
        return "StandardPbr";
    }

    private static string ToAetherLightKind(string lightKind)
    {
        switch ((lightKind ?? "point").ToLowerInvariant())
        {
            case "directional": return "Directional";
            case "spot": return "Spot";
            case "area": return "Area";
            default: return "Point";
        }
    }

    private static string EscapeAetherStr(string s)
    {
        if (string.IsNullOrEmpty(s))
        {
            return "";
        }
        return s.Replace("\\", "\\\\")
            .Replace("\"", "\\\"")
            .Replace("\r", "\\r")
            .Replace("\n", "\\n")
            .Replace("\t", "\\t");
    }

    private static string EscapeJson(string s)
    {
        if (string.IsNullOrEmpty(s))
        {
            return "";
        }
        return s.Replace("\\", "\\\\")
            .Replace("\"", "\\\"")
            .Replace("\r", "\\r")
            .Replace("\n", "\\n")
            .Replace("\t", "\\t");
    }
}
#endif
