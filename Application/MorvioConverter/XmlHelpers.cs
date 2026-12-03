// <copyright file="XmlHelpers.cs" company="AAllard">License: http://www.gnu.org/licenses/gpl.html GPL version 3.</copyright>

namespace MorvioConverter
{
    public class XmlHelpers
    {
        public static void LoadFromFile<T>(string root, string path, out T deserializedObject)
        {
            MorvioConverterExtension.XmlHelpers.LoadFromFile(root, path, out deserializedObject);

            if (deserializedObject is IXmlSerializable xmlSerializableObject)
            {
                xmlSerializableObject.OnDeserializationComplete();
            }
        }
        
        public static void SaveToFile<T>(string root, string path, T objectToSerialize)
        {
            try
            {
                MorvioConverterExtension.XmlHelpers.SaveToFile(root, path, objectToSerialize);
            }
            catch (System.Exception exception)
            {
                Diagnostics.Debug.LogError("Fail to save asset of type '" + typeof(T) + "'. The following exception was raised:\n " + exception.Message);
            }
        }
    }
}