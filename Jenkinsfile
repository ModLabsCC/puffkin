pipeline {
    agent { label 'hetzner-node-2' }

    options {
        timestamps()
        skipDefaultCheckout(true)
        disableConcurrentBuilds()
        buildDiscarder(logRotator(numToKeepStr: '15', artifactNumToKeepStr: '5'))
        timeout(time: 60, unit: 'MINUTES')
    }

    triggers {
        pollSCM('H/5 * * * *')
    }

    stages {
        stage('Build and test') {
            when {
                expression {
                    if (env.CHANGE_ID) {
                        // Only pull requests from this repository may run on this build node.
                        return !env.CHANGE_FORK && env.CHANGE_TARGET == 'main'
                    }
                    return !env.BRANCH_NAME || env.BRANCH_NAME == 'main'
                }
            }
            steps {
                deleteDir()
                checkout scm
                sh './ci/jenkins-build.sh'
            }
            post {
                always {
                    junit testResults: 'target/jenkins/junit.xml,target/jenkins/gametests.xml', allowEmptyResults: false
                }
                success {
                    archiveArtifacts artifacts: 'target/jenkins/puffkin-X64-Linux,target/jenkins/puffkin-X64-Linux.sha256,target/jenkins/status.json', fingerprint: true
                }
            }
        }
    }
}
